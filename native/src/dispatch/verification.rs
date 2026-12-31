//! Optional creation checks must consume the publisher's receipt. A fresh
//! test by filename may observe another object or discover unrelated volumes.
use super::{Control, Event, Failure, Output, Progress, Sender, Ticket, execute, request};
use qzip_core::engine::{
    EngineOptions,
    created_output::{CopyCapture, CopyProof, CreationCapture, UNCONFIRMED},
};
use serde_json::Value;
use std::sync::OnceLock;

type Answer = Result<Output, Box<Failure>>;

pub(super) fn drive(ticket: Ticket, ctl: &Control, events: &Sender<Event>) -> Answer {
    drive_with_copy(ticket, ctl, events, None)
}

// Only creation history owns copy evidence. It never goes into the returned
// JSON, a command, an event, or a persisted history entry.
pub(super) fn drive_with_copy(
    mut ticket: Ticket,
    ctl: &Control,
    events: &Sender<Event>,
    evidence: Option<&OnceLock<CopyProof>>,
) -> Answer {
    if !ticket.verify_created {
        let pending = publication_capture(&mut ticket, evidence);
        let output = execute(ticket, ctl, events, None)?;
        // The writer's success is final. A missing proof must never turn
        // it into a failed creation, trigger a test, or change its receipt.
        if let (Some((slot, capture)), Output::Receipt(value)) = (pending, &output)
            && !ctl.cancelling()
            && let Some(paths) = publication_paths(value)
            && let Some(proof) = capture.finish(&paths)
            && !ctl.cancelling()
            && !events.is_closed()
        {
            let _ = slot.set(proof);
        }
        return Ok(output);
    }
    if ticket.request.operation != "create" {
        return Err(Box::new(Failure::from(
            "此操作无法检查新建压缩包。".to_owned(),
        )));
    }
    let r = &mut ticket.request;
    let capture = CreationCapture::install(&mut r.options, &r.path);
    let options = EngineOptions {
        password: r.options.password.clone(),
        codepage: r.options.codepage,
        ..Default::default()
    };
    let output = execute(ticket, ctl, events, None)?;
    let Output::Receipt(result) = output else {
        return Err(unconfirmed(Value::Null, None));
    };
    let phase = "已创建压缩包，正在检查完整性";
    let _ = events.try_send(Event::Progress(Progress {
        phase: "checking".into(),
        message: phase.into(),
        ..Default::default()
    }));
    check_outputs(capture, result, options, evidence, |check| {
        execute(check, ctl, events, Some(phase))
    })
}

/// The ISO helper's verified mode changes the write channel and requires
/// a separate receipt and sync. Leave the ordinary writer unchanged.
/// For other known writers, split copies hash while writing. A direct or
/// staged single file can require one cancellable read before publication.
fn publication_capture<'a>(
    ticket: &mut Ticket,
    evidence: Option<&'a OnceLock<CopyProof>>,
) -> Option<(&'a OnceLock<CopyProof>, CopyCapture)> {
    let slot = evidence?;
    let r = &mut ticket.request;
    if ticket.verify_created
        || slot.get().is_some()
        || r.operation != "create"
        || r.format == "iso"
        || crate::compression::extension(&r.format).is_empty()
    {
        return None;
    }
    Some((slot, CopyCapture::install(&mut r.options, &r.path)?))
}

fn output_paths(result: &Value) -> Option<Vec<String>> {
    result["outputs"]
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect()
}

fn publication_paths(result: &Value) -> Option<Vec<String>> {
    // Only the ordinary successful create response. Source timestamp
    // warnings are independent of the archive's publication status.
    if result
        .as_object()?
        .keys()
        .any(|key| !matches!(key.as_str(), "outputs" | "input_atime"))
    {
        return None;
    }
    output_paths(result).filter(|paths| !paths.is_empty() && paths.iter().all(|p| !p.is_empty()))
}

fn check_outputs(
    capture: CreationCapture,
    mut result: Value,
    mut options: EngineOptions,
    evidence: Option<&OnceLock<CopyProof>>,
    test: impl FnOnce(Ticket) -> Answer,
) -> Answer {
    let paths = output_paths(&result);
    let Some(path) = paths.and_then(|paths| capture.take_for_test(&paths, &mut options).ok())
    else {
        return Err(unconfirmed(result, None));
    };
    let Some(proof) = options.created_check.clone() else {
        return Err(unconfirmed(result, None));
    };
    let mut check = request("test", &path);
    check.options = options;
    match test(check.into()) {
        Ok(Output::Receipt(v)) if capture.matches_receipt(&v) => {
            if let Some(slot) = evidence
                && let Some(proof) = capture.copy_proof(&v)
            {
                let _ = slot.set(proof);
            }
            result["verified"] = true.into();
            result["archive_revision"] = v["archive_revision"].clone();
            if let Some(bytes) = v["archive_bytes"].as_u64() {
                result["archive_bytes"] = bytes.into();
            }
            Ok(Output::Receipt(result))
        }
        Err(mut failure) if proof.input_confirmed() && failure.message != UNCONFIRMED => {
            failure.message = if failure.cancelled {
                "压缩包已创建，完整性检查已取消。".into()
            } else {
                format!("压缩包已创建，完整性检查未通过。{}", failure.message)
            };
            failure.receipt = Some(result);
            Err(failure)
        }
        response => Err(unconfirmed(result, response.err())),
    }
}

fn unconfirmed(mut result: Value, cause: Option<Box<Failure>>) -> Box<Failure> {
    if let Some(receipt) = result.as_object_mut() {
        receipt.remove("verified");
        receipt.insert("output_unconfirmed".to_owned(), true.into());
    }
    let mut failure = cause.unwrap_or_else(|| Box::new(Failure::from(String::new())));
    let detail = if failure.cancelled {
        "完整性检查已取消。"
    } else if failure.message == UNCONFIRMED {
        ""
    } else {
        failure.message.as_str()
    };
    failure.message = format!("已结束创建步骤。{UNCONFIRMED}{detail}");
    failure.receipt = Some(result);
    failure
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn optional_copy_capture_needs_an_unchecked_history_row_and_known_writer() {
        let slot = OnceLock::new();
        for format in crate::compression::FORMATS
            .iter()
            .map(|pair| pair.0)
            .chain(["", "unknown"])
        {
            let mut ticket = Ticket::from(request("create", r"X:\review\sample.zip"));
            ticket.request.format = format.to_owned();
            assert!(publication_capture(&mut ticket, None).is_none());
            ticket.verify_created = true;
            assert!(publication_capture(&mut ticket, Some(&slot)).is_none());
            ticket.verify_created = false;
            ticket.request.operation = "test".into();
            assert!(publication_capture(&mut ticket, Some(&slot)).is_none());
            assert!(ticket.request.options.creation_capture.is_none());
            ticket.request.operation = "create".into();
            let eligible = !matches!(format, "" | "iso" | "unknown");
            assert_eq!(
                publication_capture(&mut ticket, Some(&slot)).is_some(),
                eligible
            );
            assert_eq!(ticket.request.options.creation_capture.is_some(), eligible);
            assert!(ticket.request.options.created_check.is_none());
        }
        assert!(slot.get().is_none());
    }

    #[test]
    fn publication_only_preserves_plain_success_and_rejects_check_or_partial_receipts() {
        let value = json!({"outputs":["example.zip"], "input_atime":{"unconfirmed_sources":1}});
        assert_eq!(publication_paths(&value).unwrap(), ["example.zip"]);
        assert!(value.get("verified").is_none());
        assert_eq!(value["input_atime"]["unconfirmed_sources"], 1);
        for invalid in [
            Value::Null,
            json!({}),
            json!({"outputs":[]}),
            json!({"outputs":[""]}),
            json!({"outputs":["new.zip", 3]}),
            json!({"outputs":["new.zip"],"verified":true}),
            json!({"outputs":["new.zip"],"output_unconfirmed":true}),
            json!({"outputs":["new.zip"],"partial":true}),
            json!({"outputs":["new.zip"],"cancelled":true}),
        ] {
            assert!(publication_paths(&invalid).is_none());
        }
    }

    #[test]
    fn paths_alone_or_malformed_handoffs_never_start_a_new_read() {
        for result in [
            Value::Null,
            json!({}),
            json!({"outputs": []}),
            json!({"outputs": ["new.zip", 3]}),
            json!({"outputs": ["new.zip"], "verified": true, "input_atime": {"unconfirmed_sources":1}}),
        ] {
            let mut opts = EngineOptions::default();
            let capture = CreationCapture::install(&mut opts, "new.zip");
            let error = match check_outputs(capture, result.clone(), opts, None, |_| {
                panic!("unbound test")
            }) {
                Err(error) => error,
                Ok(_) => panic!("unbound success"),
            };
            let receipt = error.receipt.unwrap();
            assert_eq!(receipt["outputs"], result["outputs"]);
            assert_eq!(receipt["input_atime"], result["input_atime"]);
            assert_ne!(receipt["verified"], true);
            assert!(error.message.contains(UNCONFIRMED));
        }
    }
}
