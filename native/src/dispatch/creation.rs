//! One cancellation boundary and one ordered report for a creation plan.
//! Successful writes survive errors during validation. The report never
//! holds request options, passwords or encrypted input aliases.
use super::{
    Control, Event, Failure, Output, Receiver, Ticket, outcome::AtimeWarning, spawn_waiter,
    verification::drive_with_copy,
};
use qzip_core::engine::created_output::CopyProof;
use serde_json::Value;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Pending,
    Creating,
    Created,
    Verified,
    Failed,
    Cancelled,
    Unverified,
    CheckFailed,
    Unconfirmed,
    Inspect,
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "未开始",
            Self::Creating => "正在处理",
            Self::Created => "已创建",
            Self::Verified => "检查通过",
            Self::Failed => "创建失败",
            Self::Cancelled => "已取消创建",
            Self::Unverified => "已创建，未完成检查",
            Self::CheckFailed => "已创建，检查未通过",
            Self::Unconfirmed => "已创建，无法确认当前版本",
            Self::Inspect => "请先检查目标目录",
        }
    }
    pub fn can_recreate(self) -> bool {
        matches!(self, Self::Pending | Self::Failed | Self::Cancelled)
    }

    fn permits_copy(self, check_requested: bool) -> bool {
        matches!(
            (self, check_requested),
            (Self::Verified, true) | (Self::Created, false)
        )
    }
}

#[derive(Debug)]
pub struct Receipt {
    pub state: Outcome,
    pub outputs: Vec<String>,
    pub error: Option<String>,
    pub warning: Option<Box<AtimeWarning>>,
}

impl Receipt {
    pub fn openable(&self) -> Option<&str> {
        if matches!(
            self.state,
            Outcome::Created | Outcome::Verified | Outcome::CheckFailed | Outcome::Unverified
        ) {
            self.outputs.first().map(String::as_str)
        } else {
            None
        }
    }
}

pub struct Item {
    pub path: String,
    check_requested: bool,
    finished: OnceLock<Receipt>,
    evidence: OnceLock<CopyProof>,
}
impl Item {
    pub fn copy_source(&self) -> Option<(&CopyProof, &[String])> {
        let receipt = self.receipt()?;
        if !receipt.state.permits_copy(self.check_requested) || receipt.outputs.is_empty() {
            return None;
        }
        Some((self.evidence.get()?, &receipt.outputs))
    }

    pub fn receipt(&self) -> Option<&Receipt> {
        self.finished.get()
    }
}

pub struct Series {
    pub items: Vec<Item>,
    current: AtomicUsize,
}
type Run = (Arc<Series>, Control, Receiver<Event>);
type ResultRow = Result<Output, Box<Failure>>;

impl Series {
    fn new(tasks: &[Ticket]) -> Self {
        Self {
            items: tasks
                .iter()
                .map(|t| Item {
                    path: t.request.path.clone(),
                    check_requested: t.verify_created,
                    finished: OnceLock::new(),
                    evidence: OnceLock::new(),
                })
                .collect(),
            current: AtomicUsize::new(0),
        }
    }

    pub fn launch(tasks: Vec<Ticket>) -> Result<Run, String> {
        if tasks.is_empty() || tasks.iter().any(|t| t.request.operation != "create") {
            return Err("压缩计划无效，请重新选择来源。".into());
        }
        let series = Arc::new(Self::new(&tasks));
        let worker = series.clone();
        let (control, events) = spawn_waiter(move |control, events| {
            worker.perform(tasks, control, |ticket, item| {
                if events.is_closed() {
                    let _ = control.cancel();
                }
                drive_with_copy(ticket, control, events, Some(&item.evidence))
            })
        })?;
        Ok((series, control, events))
    }

    fn perform(
        &self,
        tasks: Vec<Ticket>,
        control: &Control,
        mut launch: impl FnMut(Ticket, &Item) -> ResultRow,
    ) -> ResultRow {
        let mut last = None;
        for (index, ticket) in tasks.into_iter().enumerate() {
            if control.cancelling() {
                return Err(Box::new(Failure {
                    cancelled: true,
                    ..Failure::from("压缩已取消，已创建的压缩包均已保留。".to_owned())
                }));
            }
            self.current.store(index, Ordering::Release);
            let verify = ticket.verify_created;
            let mut result = launch(ticket, &self.items[index]);
            if let Ok(output) = &result {
                let valid = matches!(output, Output::Receipt(v)
                    if v["outputs"].as_array().is_some_and(|paths| !paths.is_empty()
                        && paths.iter().all(|p| p.as_str().is_some_and(|s| !s.is_empty())))
                        && (!verify || v["verified"] == true));
                if !valid {
                    let mut failure =
                        Failure::from("缺少完整的创建结果，请检查目标目录。".to_owned());
                    failure.receipt = Some(match result {
                        Ok(Output::Receipt(value)) => value,
                        _ => Value::Null,
                    });
                    result = Err(Box::new(failure));
                }
            }
            let record = describe(&result);
            let _ = self.items[index].finished.set(record);
            last = Some(result?);
        }
        if self
            .items
            .iter()
            .any(|item| item.receipt().is_some_and(|r| r.warning.is_some()))
            && let Some(Output::Receipt(value)) = &mut last
        {
            value["partial"] = true.into();
        }
        // The last individual archive's size is not the series total.
        if self.items.len() > 1
            && let Some(Output::Receipt(Value::Object(value))) = &mut last
        {
            value.remove("archive_bytes");
        }
        last.ok_or_else(|| Box::new(Failure::from("压缩计划为空。".to_owned())))
    }

    pub fn current(&self) -> usize {
        self.current.load(Ordering::Acquire)
    }

    pub fn state(&self, index: usize, running: bool) -> Outcome {
        match self.items[index].receipt() {
            Some(value) => value.state,
            None if running && index == self.current() => Outcome::Creating,
            None => Outcome::Pending,
        }
    }

    pub fn first_output(&self) -> Option<&str> {
        self.items
            .iter()
            .find_map(|item| item.receipt()?.openable())
    }

    pub fn counts(&self) -> (usize, usize, usize) {
        let mut created = 0;
        let mut verified = 0;
        let mut pending = 0;
        for i in 0..self.items.len() {
            let outcome = self.state(i, false);
            if self.items[i]
                .receipt()
                .is_some_and(|r| !r.outputs.is_empty())
            {
                created += 1;
            }
            if outcome == Outcome::Verified {
                verified += 1;
            }
            if outcome == Outcome::Pending {
                pending += 1;
            }
        }
        (created, verified, pending)
    }
}

fn describe(result: &ResultRow) -> Receipt {
    let (value, error, cancelled, partial) = match result {
        Ok(Output::Receipt(value)) => (Some(value), None, false, false),
        Ok(Output::Directory(_)) => (None, Some("创建操作返回了目录。".into()), false, true),
        Err(failure) => (
            failure.receipt.as_ref(),
            Some(failure.message.clone()),
            failure.cancelled,
            failure.progress.partial_output.is_some(),
        ),
    };
    // A failed rollback invalidates the output list for this item only.
    // Neither a directory nor an unconfirmed volume is an archive to open.
    let outputs: Vec<_> = value
        .filter(|_| !partial)
        .and_then(|v| v["outputs"].as_array())
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    let state = if !outputs.is_empty() {
        if value.is_some_and(|v| v["output_unconfirmed"] == true) {
            Outcome::Unconfirmed
        } else if cancelled {
            Outcome::Unverified
        } else if error.is_some() {
            Outcome::CheckFailed
        } else if value.is_some_and(|v| v["verified"] == true) {
            Outcome::Verified
        } else {
            Outcome::Created
        }
    } else if partial || value.is_some() {
        // An incomplete report is not proof that writing never occurred.
        Outcome::Inspect
    } else if cancelled {
        Outcome::Cancelled
    } else {
        Outcome::Failed
    };
    Receipt {
        state,
        outputs,
        error,
        warning: value.and_then(AtimeWarning::from_report).map(Box::new),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn tasks() -> Vec<Ticket> {
        ["first.zip", "second.zip", "third.zip"]
            .into_iter()
            .map(|name| super::super::request("create", name).into())
            .collect()
    }

    #[test]
    fn copy_requires_the_requested_success_state_and_private_evidence() {
        for requested in [true, false] {
            assert_eq!(Outcome::Verified.permits_copy(requested), requested);
            assert_eq!(Outcome::Created.permits_copy(requested), !requested);
            for state in [
                Outcome::Pending,
                Outcome::Creating,
                Outcome::Failed,
                Outcome::Cancelled,
                Outcome::Unverified,
                Outcome::CheckFailed,
                Outcome::Unconfirmed,
                Outcome::Inspect,
            ] {
                assert!(!state.permits_copy(requested));
            }
            let mut tasks = tasks();
            tasks.truncate(1);
            tasks[0].verify_created = requested;
            let series = Series::new(&tasks);
            let result = series.perform(tasks, &Control::default(), |ticket, _| {
                let mut value = json!({"outputs":[ticket.request.path]});
                if requested {
                    value["verified"] = true.into();
                }
                Ok(Output::Receipt(value))
            });
            assert!(result.is_ok());
            assert_eq!(series.counts(), (1, usize::from(requested), 0));
            assert!(series.items[0].copy_source().is_none());
        }
    }

    #[test]
    fn retry_includes_only_unpublished_outputs_and_stops_at_first_failure() {
        let tasks = tasks();
        let series = Series::new(&tasks);
        let mut called = 0;
        let result = series.perform(tasks, &Control::default(), |ticket, _| {
            called += 1;
            if called == 2 {
                return Err(Box::new(Failure::from("cannot create".to_owned())));
            }
            Ok(Output::Receipt(
                json!({"outputs":[ticket.request.path], "verified":true}),
            ))
        });
        assert!(result.is_err());
        assert_eq!(called, 2);
        assert_eq!(series.counts(), (1, 1, 1));
        assert_eq!(series.state(0, false), Outcome::Verified);
        assert!(!series.state(0, false).can_recreate());
        assert!(series.state(1, false).can_recreate());
        assert!(series.state(2, false).can_recreate());
    }
    #[test]
    fn cancellation_during_verification_retains_every_volume() {
        let tasks = tasks();
        let series = Series::new(&tasks);
        let result = series.perform(tasks, &Control::default(), |_, _| {
            Err(Box::new(Failure {
                cancelled: true,
                receipt: Some(json!({"outputs":["a.001","a.002"]})),
                ..Failure::from("cancel".to_owned())
            }))
        });
        assert!(result.is_err());
        assert_eq!(series.state(0, false), Outcome::Unverified);
        assert!(!series.state(0, false).can_recreate());
        assert_eq!(
            series.items[0].receipt().unwrap().outputs,
            ["a.001", "a.002"]
        );
        assert_eq!(series.counts(), (1, 0, 2));
    }
    #[test]
    fn a_failed_integrity_check_never_recreates_the_written_volumes() {
        let tasks = tasks();
        let series = Series::new(&tasks);
        let result = series.perform(tasks, &Control::default(), |_, _| {
            Err(Box::new(Failure {
                receipt: Some(json!({"outputs":["a.zip.001","a.zip.002"]})),
                ..Failure::from("integrity check failed".to_string())
            }))
        });
        assert!(result.is_err());
        let row = series.items[0].receipt().unwrap();
        assert_eq!(row.error.as_deref(), Some("integrity check failed"));
        assert_eq!(row.outputs, ["a.zip.001", "a.zip.002"]);
        assert_eq!(row.state, Outcome::CheckFailed);
        assert!(!row.state.can_recreate());
        assert_eq!(series.counts(), (1, 0, 2));
        assert_eq!(series.first_output(), Some("a.zip.001"));
    }

    #[test]
    fn verified_outputs_keep_access_time_warnings_even_if_later_items_succeed() {
        for count in [1, 3] {
            for warning in [
                json!({"unconfirmed_sources":1}),
                json!({"unavailable_handles":1}),
                json!({"backend_best_effort":true}),
            ] {
                let mut tasks = tasks();
                tasks.truncate(count);
                let series = Series::new(&tasks);
                let result = series.perform(tasks, &Control::default(), |ticket, _| {
                    let path = ticket.request.path;
                    let mut value = json!({"outputs":[path],"verified":true});
                    if path == "first.zip" {
                        value["input_atime"] = warning.clone();
                    }
                    Ok(Output::Receipt(value))
                });
                let Ok(Output::Receipt(last)) = result else {
                    panic!("missing creation receipt")
                };
                assert_eq!(super::super::outcome::status(&last, false), "部分完成");
                assert_eq!(series.counts(), (count, count, 0));
                assert!(series.items[0].receipt().unwrap().warning.is_some());
                assert!(
                    series
                        .items
                        .iter()
                        .all(|i| !i.receipt().unwrap().state.can_recreate())
                );
                assert!(
                    series
                        .items
                        .iter()
                        .skip(1)
                        .all(|i| i.receipt().unwrap().warning.is_none())
                );
            }
        }
    }

    #[test]
    fn partial_series_keeps_each_source_warning_with_its_own_archive_and_error() {
        let tasks = tasks();
        let series = Series::new(&tasks);
        let result = series.perform(tasks, &Control::default(), |ticket, _| {
            let first = ticket.request.path == "first.zip";
            let source = if first { "one.txt" } else { "two.txt" };
            let receipt = json!({
                "outputs":[ticket.request.path], "verified":first,
                "input_atime":{"unavailable_handles":1,
                    "warnings":[{"source":source,"phase":"suppress_updates"}]}
            });
            if first {
                Ok(Output::Receipt(receipt))
            } else {
                Err(Box::new(Failure {
                    receipt: Some(receipt),
                    ..Failure::from("integrity check failed".to_owned())
                }))
            }
        });
        assert!(result.is_err());
        assert_eq!(series.state(0, false), Outcome::Verified);
        assert_eq!(series.state(1, false), Outcome::CheckFailed);
        assert_eq!(series.state(2, false), Outcome::Pending);
        for (i, source) in ["one.txt", "two.txt"].into_iter().enumerate() {
            let row = series.items[i].receipt().unwrap();
            let details = row.warning.as_ref().unwrap();
            assert_eq!(details.reasons.len(), 1);
            assert_eq!(details.reasons[0].0, source);
            assert!(!row.state.can_recreate());
            assert_eq!(
                row.error.as_deref(),
                (i == 1).then_some("integrity check failed")
            );
        }
    }

    #[test]
    fn incomplete_rollback_stops_the_series_and_keeps_only_confirmed_output_actions() {
        for cancelled in [false, true] {
            for failure_index in 0..=1 {
                let tasks = tasks();
                let series = Series::new(&tasks);
                let mut index = 0;
                let result = series.perform(tasks, &Control::default(), |ticket, _| {
                    if index == failure_index {
                        let mut failure = Failure::from("volume rollback incomplete".to_string());
                        failure.cancelled = cancelled;
                        failure.receipt = Some(json!({"outputs":["uncertain.zip.001"]}));
                        failure.progress.partial_output = Some(qzip_core::engine::PartialOutput {
                            destination: r"X:\target".into(),
                            retained: 0,
                            cleanup_incomplete: true,
                        });
                        return Err(Box::new(failure));
                    }
                    index += 1;
                    Ok(Output::Receipt(
                        json!({"outputs":[ticket.request.path], "verified":true}),
                    ))
                });
                assert!(result.is_err());
                assert_eq!(series.state(failure_index, false), Outcome::Inspect);
                assert!(!series.state(failure_index, false).can_recreate());
                assert!(
                    series.items[failure_index]
                        .receipt()
                        .unwrap()
                        .outputs
                        .is_empty()
                );
                assert_eq!(
                    series.first_output(),
                    (failure_index == 1).then_some("first.zip")
                );
                assert_eq!(
                    series.counts(),
                    (failure_index, failure_index, 2 - failure_index)
                );
                assert_eq!(series.state(failure_index + 1, false), Outcome::Pending);
                assert!(series.state(failure_index + 1, false).can_recreate());
            }
        }
    }

    #[test]
    fn stale_outputs_remain_in_history_but_are_never_opened_or_recreated() {
        for earlier in [false, true] {
            let tasks = tasks();
            let series = Series::new(&tasks);
            let index = usize::from(earlier);
            let result = series.perform(tasks, &Control::default(), |t, _| {
                if earlier && t.request.path == "first.zip" {
                    return Ok(Output::Receipt(
                        json!({"outputs": ["first.zip"], "verified": true}),
                    ));
                }
                Err(Box::new(Failure {
                    receipt: Some(
                        json!({"outputs":["late.001", "late.002"], "output_unconfirmed":true}),
                    ),
                    ..Failure::from("not current".to_owned())
                }))
            });
            assert!(result.is_err());
            let receipt = series.items[index].receipt().unwrap();
            assert_eq!(receipt.state, Outcome::Unconfirmed);
            assert!(!receipt.state.can_recreate());
            assert_eq!(receipt.outputs, ["late.001", "late.002"]);
            assert_eq!(receipt.openable(), None);
            assert_eq!(series.first_output(), earlier.then_some("first.zip"));
            assert_eq!(series.counts(), (index + 1, index, 2 - index));
        }
    }

    #[test]
    fn malformed_success_never_authorizes_recreating_uncertain_files() {
        let tasks = tasks();
        let series = Series::new(&tasks);
        assert!(
            series
                .perform(tasks, &Control::default(), |_, _| {
                    Ok(Output::Receipt(json!({"outputs":[]})))
                })
                .is_err()
        );
        assert_eq!(series.state(0, false), Outcome::Inspect);
        assert!(!series.state(0, false).can_recreate());
        assert_eq!(series.state(1, false), Outcome::Pending);
    }
    #[test]
    fn cancel_between_outputs_never_dispatches_the_next_archive() {
        let tasks = tasks();
        let series = Series::new(&tasks);
        let control = Control::default();
        let result = series.perform(tasks, &control, |ticket, _| {
            control.cancel().unwrap();
            Ok(Output::Receipt(json!({"outputs":[ticket.request.path]})))
        });
        assert!(matches!(result,Err(e) if e.cancelled));
        assert_eq!(series.counts(), (1, 0, 2));
        assert_eq!(series.first_output(), Some("first.zip"));
    }
}
