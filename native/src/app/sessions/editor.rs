//! A direct write is not an exit request. Only its exact completed job can
//! authorize checking whether that editor session is safe to detach.
use serde_json::Value;

pub(in crate::app) struct EditorSave {
    job: u64,
    pub(in crate::app) session: u64,
    pub(in crate::app) member: String,
    finish: bool,
    written: Option<bool>,
}

impl EditorSave {
    pub(in crate::app) fn new(job: u64, session: u64, member: String, finish: bool) -> Self {
        Self {
            job,
            session,
            member,
            finish,
            written: None,
        }
    }

    pub(super) fn record(pending: &mut Option<Self>, job: u64, success: bool, receipt: &Value) {
        let Some(save) = pending.as_mut().filter(|save| save.job == job) else {
            return;
        };
        if !success {
            // Cancellation, partial commits, and recovery warnings all leave
            // the editor in the registry. The task owns the exact diagnostic.
            *pending = None;
            return;
        }
        let parents = receipt["written_parents"].as_array();
        save.written = match (receipt["saved"].as_bool(), parents) {
            (Some(true), Some(paths))
                if receipt["unchanged"] != true
                    && !paths.is_empty()
                    && paths
                        .iter()
                        .all(|p| p.as_str().is_some_and(|s| !s.is_empty())) =>
            {
                Some(true)
            }
            (Some(false), Some(paths)) if receipt["unchanged"] == true && paths.is_empty() => {
                Some(false)
            }
            _ => None,
        };
    }

    pub(in crate::app) fn finish(&self) -> bool {
        self.finish && self.written.is_some()
    }

    pub(in crate::app) fn status(&self) -> &'static str {
        match (self.written, self.finish) {
            (Some(true), true) => "已写回编辑内容",
            (Some(false), true) => "内容未改变，原包保持不变",
            (Some(true), false) => "已写回，编辑会话仍然打开。后续更改需再次确认写回。",
            (Some(false), false) => "内容未改变，编辑会话仍然打开。",
            (None, _) => "未能确认完整的写回结果。请在“编辑中的文件”核对工作副本。",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::EditorSave;
    use serde_json::json;

    fn request(finish: bool) -> Option<EditorSave> {
        Some(EditorSave::new(7, 21, "notes.txt".into(), finish))
    }

    #[test]
    fn explicit_finish_is_bound_to_the_exact_editor_job() {
        let saved = json!({"saved":true,"written_parents":["inner.zip","outer.zip"]});
        for finish in [true, false] {
            let mut pending = request(finish);
            EditorSave::record(&mut pending, 8, true, &saved);
            assert!(!pending.as_ref().unwrap().finish());
            EditorSave::record(&mut pending, 8, false, &saved);
            EditorSave::record(&mut pending, 7, true, &saved);
            let done = pending.unwrap();
            assert_eq!(done.session, 21);
            assert_eq!(done.finish(), finish);
            assert_eq!(done.written, Some(true));
            assert_eq!(done.status().contains("仍然打开"), !finish);
        }
    }

    #[test]
    fn a_conflict_partial_write_or_missing_receipt_never_ends_an_editor() {
        let mut failed = request(true);
        EditorSave::record(
            &mut failed,
            7,
            false,
            &json!({"written_parents":["inner.zip"]}),
        );
        assert!(failed.is_none());
        for receipt in [
            json!({}),
            json!({"saved":true,"written_parents":[]}),
            json!({"saved":true,"written_parents":[""]}),
            json!({"saved":false,"written_parents":[]}),
            json!({"saved":true,"unchanged":true,"written_parents":["a.zip"]}),
        ] {
            let mut pending = request(true);
            EditorSave::record(&mut pending, 7, true, &receipt);
            assert!(!pending.unwrap().finish());
        }
    }

    #[test]
    fn unchanged_copy_may_end_but_never_claims_a_write() {
        let mut pending = request(true);
        EditorSave::record(
            &mut pending,
            7,
            true,
            &json!({"saved":false,"unchanged":true,"written_parents":[]}),
        );
        let done = pending.unwrap();
        assert!(done.finish());
        assert_eq!(done.written, Some(false));
        assert!(done.status().contains("未改变"));
    }
}
