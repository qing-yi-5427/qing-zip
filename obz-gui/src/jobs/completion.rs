use super::{Job, JobControl, JobState, OperationResponse, Slot};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{atomic::Ordering, Arc, Condvar, Mutex};

impl Job {
    pub(super) fn new(slot: Slot, control: JobControl, matched_id: Option<String>) -> Self {
        Self {
            slot,
            control,
            state: Mutex::new(JobState {
                status: "running".into(),
                result: None,
                error: None,
            }),
            finished: Condvar::new(),
            matched_id,
        }
    }

    pub(super) fn finish(
        &self,
        result: Result<OperationResponse, String>,
        written_parents: Vec<String>,
        verification: Option<crate::verification::Pending>,
        finished: impl FnOnce(bool),
    ) {
        // Each owner must finish before waking the waiter. A panicking hook
        // must neither skip the next owner nor strand a slot in "running".
        let verified = catch_unwind(AssertUnwindSafe(|| {
            if let Some(pending) = verification {
                pending.finish(result.is_ok() && !self.control.cancelled.load(Ordering::SeqCst));
            }
        }))
        .is_ok();
        let notified =
            catch_unwind(AssertUnwindSafe(|| finished(verified && result.is_ok()))).is_ok();

        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let cancelled = self.control.cancelled.load(Ordering::SeqCst);
        match result {
            Ok(value) if !verified || !notified => {
                state.status = "failed".into();
                state.error = Some("任务已执行，收尾时出现异常，请先核对结果。".into());
                // Writes may already have committed. Keep their receipt for
                // review, but never offer a failed listing for consumption.
                if matches!(value, OperationResponse::Json(_)) {
                    state.result = Some(Arc::new(value));
                }
            }
            Ok(value) => {
                let session =
                    matches!(&value, OperationResponse::Json(v) if v.get("deep_session").is_some());
                state.status = if cancelled && session {
                    "cancelled"
                } else {
                    "complete"
                }
                .into();
                state.result = Some(Arc::new(value));
            }
            Err(error) => {
                state.status = if cancelled { "cancelled" } else { "failed" }.into();
                state.error = Some(if written_parents.is_empty() {
                    error
                } else {
                    format!(
                        "已写回 {} 层，向外保存未完成。{error}",
                        written_parents.len()
                    )
                });
                if !written_parents.is_empty() {
                    state.result = Some(Arc::new(OperationResponse::Json(serde_json::json!({
                        "partial": true, "saved": false, "written_parents": written_parents
                    }))));
                }
            }
        }
        self.finished.notify_all();
        drop(state);
        super::idle::completed();
    }
}
