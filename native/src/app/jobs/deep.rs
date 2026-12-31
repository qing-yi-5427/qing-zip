//! A continuation belongs to a session, never to a reusable operation draft.
//! Credentials, replacement approval and recycling consent are per attempt.
use super::{Failure, Intent, Job, Output, Ticket, Value};
use qzip_core::engine::deep_extract::Settings;

pub(in crate::app) struct Deep {
    pub session: Option<u64>,
    pub limits: Settings,
    pub policy: &'static str,
    pub open: bool,
    pub close: bool,
}

impl Deep {
    pub(super) fn capture(ticket: &Ticket, intent: &Intent) -> Option<Box<Self>> {
        let request = &ticket.request;
        if !matches!(
            request.operation.as_str(),
            "deep-extract" | "deep-resume" | "deep-discard"
        ) {
            return None;
        }
        let (open, close) = match intent {
            Intent::Extract { open, close } => (*open, *close),
            _ => (false, false),
        };
        Some(Box::new(Self {
            session: request.deep_session,
            limits: request.deep.clone().unwrap_or_default(),
            policy: match request.options.overwrite.as_str() {
                "skip" => "skip",
                "rename" => "rename",
                _ => "error",
            },
            open,
            close,
        }))
    }
}

fn active_session(v: &Value) -> Option<u64> {
    if v["finished"] == false && v["session_closed"] != true {
        v["deep_session"].as_u64()
    } else {
        None
    }
}

// A cancelled worker can return the same authoritative session snapshot as
// a successful worker. A failed admission with no receipt changes nothing.
pub(super) fn returned_session(result: &Result<Output, Box<Failure>>) -> Option<u64> {
    let report = match result {
        Ok(Output::Receipt(v)) => v,
        Err(failure) => failure.receipt.as_ref()?,
        Ok(Output::Directory(_)) => return None,
    };
    report["deep_session"].as_u64()
}

impl Job {
    pub fn active_session(&self) -> Option<u64> {
        active_session(&self.receipt)
    }

    pub fn retained(&self) -> bool {
        self.running() || self.active_session().is_some()
    }

    pub(super) fn supersede(&mut self, session: u64) {
        if self.active_session() == Some(session) {
            self.status = "已续接";
            std::sync::Arc::make_mut(&mut self.receipt)["session_closed"] = true.into();
            self.deep = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{
        jobs::{output_path, retry},
        request,
    };
    use serde_json::json;

    #[test]
    fn planned_destination_is_never_a_deep_output() {
        let mut v = json!({
            "deep_session": 12, "finished": false, "destination":"planned",
            "recovery_path": "private", "outputs": [], "files":0,
        });
        assert_eq!(output_path(&v), "");
        v["outputs"] = json!(["first", "second"]);
        assert_eq!(output_path(&v), "first");
        v["finished"] = true.into();
        assert_eq!(output_path(&v), "first");
        assert_eq!(output_path(&json!({"destination":"ordinary"})), "ordinary");
    }

    #[test]
    fn cancelled_snapshot_replaces_the_previous_session_but_an_admission_error_does_not() {
        let mut v = json!({"deep_session": 15, "finished": false, "cancelled": true});
        assert_eq!(active_session(&v), Some(15));
        let mut failure = Failure::from(String::from("stopped"));
        failure.cancelled = true;
        assert_eq!(returned_session(&Err(Box::new(failure))), None);
        let failure = Failure {
            cancelled: true,
            receipt: Some(v.clone()),
            ..Failure::from(String::from("stopped"))
        };
        assert_eq!(returned_session(&Err(Box::new(failure))), Some(15));
        v["session_closed"] = true.into();
        assert_eq!(active_session(&v), None);
        v["session_closed"] = false.into();
        v["finished"] = true.into();
        assert_eq!(active_session(&v), None);
        assert_eq!(returned_session(&Ok(Output::Receipt(v))), Some(15));
    }

    #[test]
    fn continuation_keeps_session_limits_and_completion_choices_without_replay_consent() {
        let mut ticket = Ticket::from(request("deep-resume", "input.zip"));
        ticket.request.deep = Some(Settings {
            depth: 19,
            reserve_bytes: (2 << 30) + 1,
            ..Settings::default()
        });
        ticket.request.deep_session = Some(23);
        ticket.request.deep_skip = true;
        ticket.request.options.overwrite = "rename".into();
        let intent = Intent::Extract {
            open: true,
            close: true,
        };
        let d = Deep::capture(&ticket, &intent).unwrap();
        assert_eq!(d.session, Some(23));
        assert_eq!(d.limits.depth, 19);
        assert_eq!(d.limits.reserve_bytes, (2 << 30) + 1);
        assert!(d.open && d.close);
        assert_eq!(d.policy, "rename");
        assert!(retry::draft(&mut ticket, &intent).is_none());
        ticket.request.options.overwrite = "overwrite".into();
        assert_eq!(Deep::capture(&ticket, &intent).unwrap().policy, "error");
    }
}
