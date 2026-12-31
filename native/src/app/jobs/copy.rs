//! A complete receipt and a verified private selection must both precede
//! publication. Never surface temporary staging paths as recoverable outputs.
use super::{Failure, Output, dispatch};
use serde_json::json;

type Completed = Result<Output, Box<Failure>>;

fn cancelled() -> Box<Failure> {
    Box::new(Failure {
        cancelled: true,
        ..Failure::from("复制已取消。".to_owned())
    })
}

pub(super) fn verify(
    result: Completed,
    destination: &str,
    check_paths: impl FnOnce() -> Result<(), String>,
) -> Completed {
    let Output::Receipt(receipt) = result? else {
        return Err(Box::new(Failure::from("未收到选区导出结果。".to_owned())));
    };
    if receipt["cancelled"] == true {
        return Err(cancelled());
    }
    if receipt["destination"].as_str() != Some(destination)
        || receipt["files"].as_u64().is_none()
        || receipt["finished"] == false
        || dispatch::outcome::partial(&receipt)
    {
        return Err(Box::new(Failure::from(
            "未完整导出选区，剪贴板未更改。".to_owned(),
        )));
    }
    check_paths().map_err(|e| Box::new(Failure::from(e)))?;
    Ok(Output::Receipt(
        json!({"files": receipt["files"], "clipboard": true}),
    ))
}

pub(super) fn publish(
    result: Completed,
    interrupted: bool,
    offer: impl FnOnce() -> Result<(), String>,
) -> Completed {
    let result = result?;
    if interrupted {
        return Err(cancelled());
    }
    offer().map_err(|e| Box::new(Failure::from(e)))?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::{Output, publish, verify};
    use serde_json::json;

    #[test]
    fn incomplete_wrong_or_cancelled_output_never_replaces_the_previous_selection() {
        for receipt in [
            json!({}),
            json!({"destination":"changed", "files":1}),
            json!({"destination":"private", "files":1, "skipped":1}),
            json!({"destination":"private", "files":1, "partial":true}),
            json!({"destination":"private", "files":1, "finished":false}),
            json!({"destination":"private", "files":1, "cancelled":true}),
        ] {
            let result = verify(Ok(Output::Receipt(receipt)), "private", || panic!());
            assert!(publish(result, false, || panic!()).is_err());
        }
    }

    #[test]
    fn confirmation_and_cancellation_both_precede_publication() {
        let stage = || Ok(Output::Receipt(json!({"destination":"private", "files":0})));
        let missing = verify(stage(), "private", || Err("missing".into()));
        assert!(publish(missing, false, || panic!()).is_err());
        let ready = || verify(stage(), "private", || Ok(()));
        assert!(publish(ready(), true, || panic!()).is_err_and(|e| e.cancelled));
        assert!(publish(ready(), false, || Err("busy".into())).is_err_and(|e| e.message == "busy"));
        let mut called = false;
        let result = publish(ready(), false, || {
            called = true;
            Ok(())
        });
        assert!(called);
        assert!(
            matches!(result, Ok(Output::Receipt(value)) if value["files"]==0 && value["destination"].is_null())
        );
    }
}
