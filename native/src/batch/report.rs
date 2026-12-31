use super::{Mode, Plan, Policy, Status};
use qzip_core::operations::OperationResponse;
use qing_desktop::jobs::Snapshot;
use serde_json::Value;
use std::{fmt, sync::Arc};

#[derive(Clone)]
pub(super) struct Selection {
    pub names: Vec<String>,
    pub revision: String,
    pub destination: String,
}

#[derive(Clone)]
pub struct DeepPause {
    pub session: u64,
    pub node: Option<usize>,
    pub source: String,
    pub reason: String,
    pub remaining: usize,
}

#[derive(Clone)]
pub struct Entry {
    pub path: String,
    pub dest: String,
    pub status: Status,
    pub message: String,
    pub has_output: bool,
    pub output: Option<String>,
    pub output_incomplete: bool,
    pub written: Option<u64>,
    pub skipped: usize,
    pub renamed: usize,
    pub awaiting_review: bool,
    pub recovery: Option<String>,
    pub deep: Option<DeepPause>,
    pub(super) selected: Option<Arc<Selection>>,
    retry: Option<Arc<Selection>>,
    // Keep detailed outcomes by reference. The UI may inspect one row without
    // duplicating thousands of paths on every progress update.
    outcomes: Option<Arc<OperationResponse>>,
    pub(super) prior_outcomes: bool,
}

impl Entry {
    pub(super) fn new(path: String, dest: String) -> Self {
        Self {
            path,
            dest,
            status: Status::Pending,
            message: String::new(),
            has_output: false,
            output: None,
            output_incomplete: false,
            written: None,
            skipped: 0,
            renamed: 0,
            awaiting_review: false,
            recovery: None,
            deep: None,
            selected: None,
            retry: None,
            outcomes: None,
            prior_outcomes: false,
        }
    }

    pub fn skipped_members(&self) -> &[String] {
        self.retry
            .as_ref()
            .map_or(&[], |selection| selection.names.as_slice())
    }
    pub fn outcomes(&self) -> Option<&Value> {
        match self.outcomes.as_deref()? {
            OperationResponse::Json(v) => Some(v),
            _ => None,
        }
    }

    pub(super) fn failure(&mut self, message: String) {
        self.status = Status::Failed;
        self.awaiting_review =
            message.contains(qzip_core::engine::operation_preview::STALE_CONFLICTS);
        self.message = message;
    }

    pub(super) fn record(&mut self, mode: Mode, snapshot: Snapshot) {
        let cancelled = snapshot.status == "cancelled";
        if let Some(partial) = snapshot.progress.partial_output {
            self.status = Status::Partial;
            self.output_incomplete = true;
            let error = snapshot.error.as_deref().unwrap_or("任务中断");
            self.message = format!(
                "{error} · {}",
                crate::ui::messages::partial_output(&partial)
            );
            self.has_output = !partial.destination.is_empty();
            self.output = self.has_output.then_some(partial.destination);
            return;
        }
        if snapshot.status != "complete" {
            if cancelled {
                self.status = Status::Cancelled;
                self.message = snapshot
                    .error
                    .unwrap_or_else(|| "已取消，原包已保留。".into());
            } else {
                self.failure(snapshot.error.unwrap_or_else(|| "任务未完成。".into()));
            }
            return;
        }
        let Some(OperationResponse::Json(value)) = snapshot.result.as_deref() else {
            self.failure("引擎未返回可核对的结果。".into());
            return;
        };
        if mode == Mode::Test {
            if value["valid"].as_bool() == Some(true) {
                self.status = Status::Complete;
                self.message = "完整性检查通过".into();
            } else {
                self.failure("完整性检查未通过。".into())
            }
            return;
        }

        let Some(written) = value["files"].as_u64() else {
            self.status = Status::Partial;
            self.output_incomplete = true;
            self.message = "未能核对已写入的文件数，请检查输出目录。".into();
            return;
        };
        self.status = if value["partial"] == true || value["archive_verified"] == false {
            Status::Partial
        } else {
            Status::Complete
        };
        let destination = text(value, "destination");
        self.output = text(value, "output_directory").or_else(|| destination.clone());
        self.written = Some(self.written.unwrap_or(0).saturating_add(written));
        self.skipped = count(value, "skipped");
        let renamed = count(value, "renamed");
        self.renamed = self.renamed.saturating_add(renamed);
        self.has_output |= self.output.is_some() && (written > 0 || self.skipped == 0);
        self.retry = None;
        if let Some(selection) = crate::dispatch::outcome::skipped(value) {
            self.retry = Some(Arc::new(Selection {
                names: selection.names(),
                revision: selection.revision.to_owned(),
                destination: selection.destination.to_owned(),
            }));
        }
        self.message = counts(self.written, self.skipped, self.renamed);
        if self.skipped > 0 && self.retry.is_none() {
            self.message
                .push_str(" · 无完整的跳过清单，请核对目标目录。");
        }
        // A successful retry can publish without a rename if the conflict
        // disappeared. The previous skip paths no longer describe this run.
        self.outcomes = if self.skipped > 0 || renamed > 0 {
            snapshot.result
        } else {
            None
        };
        self.prior_outcomes = false;
    }
}

fn text(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}
fn count(v: &Value, key: &str) -> usize {
    v[key].as_u64().unwrap_or(0) as usize
}

fn counts(written: Option<u64>, skipped: usize, renamed: usize) -> String {
    let mut parts = Vec::new();
    if let Some(n) = written {
        parts.push(if n == 0 {
            "未新增文件".to_string()
        } else {
            format!("已写入 {n} 个文件")
        });
    }
    if skipped != 0 {
        parts.push(format!("跳过 {skipped} 项"));
    }
    if renamed != 0 {
        parts.push(format!("改名 {renamed} 项"));
    }
    parts.join(" · ")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub total: usize,
    pub complete: usize,
    pub partial: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub interrupted: usize,
    pub pending: usize,
    pub awaiting_review: usize,
    pub skipped_archives: usize,
    pub retryable_skips: usize,
    pub output_incomplete: bool,
    pub has_output: bool,
    pub written: Option<u64>,
    pub skipped: usize,
    pub renamed: usize,
}

impl Summary {
    pub(super) fn from_entries(entries: &[Entry], mode: Mode) -> Self {
        let mut s = Self {
            total: entries.len(),
            written: (mode != Mode::Test).then_some(0),
            ..Default::default()
        };
        for e in entries {
            s.retryable_skips += usize::from(e.retry.is_some());
            match e.status {
                Status::Complete if e.skipped > 0 && e.written == Some(0) => {
                    s.skipped_archives += 1
                }
                Status::Complete => s.complete += 1,
                Status::Partial => s.partial += 1,
                Status::Failed if e.awaiting_review => s.awaiting_review += 1,
                Status::Failed => s.failed += 1,
                Status::Cancelled => s.cancelled += 1,
                Status::Interrupted => s.interrupted += 1,
                Status::Pending => s.pending += 1,
            }
            s.written = match e.status {
                Status::Complete => s
                    .written
                    .zip(e.written)
                    .and_then(|(sum, n)| sum.checked_add(n)),
                Status::Partial | Status::Cancelled | Status::Interrupted => None,
                _ => s.written,
            };
            s.output_incomplete |= e.output_incomplete;
            s.has_output |= e.has_output;
            s.skipped = s.skipped.saturating_add(e.skipped);
            s.renamed = s.renamed.saturating_add(e.renamed);
        }
        s
    }

    pub fn attention(&self) -> bool {
        self.complete != self.total || self.skipped > 0 || self.output_incomplete
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut fields = Vec::new();
        for (name, n) in [
            ("已完成", self.complete),
            ("部分完成", self.partial),
            ("失败", self.failed),
            ("已取消", self.cancelled),
            ("曾中断", self.interrupted),
            ("未开始", self.pending),
            ("整包跳过", self.skipped_archives),
            ("待确认", self.awaiting_review),
        ] {
            if n > 0 {
                fields.push(format!("{name} {n}"))
            }
        }
        if self.output_incomplete {
            fields.push("写入数不完整".into())
        }
        if self.skipped > 0 || self.renamed > 0 || (self.complete > 0 && self.written.is_some()) {
            fields.push(counts(self.written, self.skipped, self.renamed));
        }
        write!(f, "{}", fields.join(" · "))
    }
}

#[derive(Clone)]
pub struct Report {
    pub entries: Vec<Entry>,
    pub summary: Summary,
    pub destination: String,
    pub mode: Mode,
    pub policy: Policy,
    pub warnings: Vec<String>,
    pub deep: Option<Arc<super::DeepReceipt>>,
    pub(super) revision: Option<String>,
    pub(super) restored: bool,
}

impl Report {
    pub(super) fn new(
        entries: Vec<Entry>,
        destination: String,
        mode: Mode,
        policy: Policy,
    ) -> Self {
        Self {
            summary: Summary::from_entries(&entries, mode),
            entries,
            destination,
            mode,
            policy,
            warnings: Vec::new(),
            deep: None,
            revision: None,
            restored: false,
        }
    }
    pub(super) fn refresh(&mut self) {
        self.summary = Summary::from_entries(&self.entries, self.mode);
        if let Some(receipt) = self.deep.as_ref() {
            self.summary.written = receipt.complete().then_some(receipt.files);
        }
    }
    pub fn is_saved(&self) -> bool {
        self.revision.is_some()
    }
    pub fn restored(&self) -> bool {
        self.restored
    }
    pub fn active_deep(&self) -> Option<(usize, &DeepPause)> {
        if self.mode != Mode::Deep {
            return None;
        }
        self.entries
            .iter()
            .enumerate()
            .find_map(|(i, e)| Some((i, e.deep.as_ref()?)))
    }
    fn next_round(&self) -> Self {
        let mut report = self.clone();
        report.warnings.clear();
        // Untouched entries and retries failing before the next receipt
        // retain read-only history. This flag never authorizes another write.
        for entry in &mut report.entries {
            entry.prior_outcomes = entry.outcomes.is_some();
        }
        report
    }

    pub fn resume(&self) -> Result<Plan, String> {
        if self.active_deep().is_some() {
            return Err("请先继续或结束当前深度解压会话。".into());
        }
        if self.summary.pending == 0 {
            return Err("没有未开始的项目。".into());
        }
        Ok(Plan::from_report(self.next_round()))
    }

    pub fn retry_failed(&self) -> Result<Plan, String> {
        self.retry(false)
    }
    pub fn retry_skipped(&self) -> Result<Plan, String> {
        self.retry(true)
    }
    fn retry(&self, skipped: bool) -> Result<Plan, String> {
        if self.is_saved() || self.summary.pending > 0 || self.active_deep().is_some() {
            return Err("请先处理本批次未完成的项目。".into());
        }
        let mut report = self.next_round();
        let mut recheck = true;
        for e in &mut report.entries {
            if skipped {
                let Some(selection) = e.retry.take() else {
                    continue;
                };
                e.selected = Some(selection);
            } else if e.status != Status::Failed {
                continue;
            }
            recheck &= e.awaiting_review;
            e.status = Status::Pending;
            e.awaiting_review = false;
            e.message.clear();
        }
        if skipped {
            report.policy = Policy::Rename
        } else if report.policy == Policy::Overwrite && !recheck {
            report.policy = Policy::Error
        }
        report.refresh();
        if report.summary.pending == 0 {
            return Err("没有符合条件的重试项目。".into());
        }
        Ok(Plan::from_report(report))
    }
}

#[cfg(test)]
mod receipt_tests {
    use super::*;
    use serde_json::json;

    fn delivered(data: Value) -> Snapshot {
        Snapshot {
            id: 1,
            status: "complete".into(),
            progress: qzip_core::engine::JobControl::new().snapshot(),
            error: None,
            result: Some(Arc::new(OperationResponse::Json(data))),
        }
    }

    fn skipped() -> Report {
        let mut entry = Entry::new("source.zip".into(), r"C:\output".into());
        entry.record(
            Mode::Extract,
            delivered(json!({
                "files": 2, "skipped": 1, "archive_revision": "fixture",
                "destination": r"C:\output", "skipped_members": ["a.txt"],
                "skipped_paths": [r"C:\output\a.txt"]
            })),
        );
        Report::new(
            vec![entry],
            r"C:\output".into(),
            Mode::Extract,
            Policy::Skip,
        )
    }

    #[test]
    fn a_retry_without_a_new_receipt_keeps_history_but_no_skip_permission() {
        let first = skipped();
        let mut next = first.retry_skipped().unwrap().entries()[0].clone();
        next.failure("no new result".into());
        assert!(next.prior_outcomes);
        assert_eq!(next.outcomes().unwrap()["skipped_members"][0], "a.txt");
        assert!(next.skipped_members().is_empty());
        assert!(!first.entries[0].prior_outcomes);
        assert_eq!(first.entries[0].skipped_members()[0], "a.txt");
    }

    #[test]
    fn untouched_history_is_shared_without_duplication_on_resume() {
        let mut previous = skipped();
        previous
            .entries
            .push(Entry::new("next.zip".into(), "out".into()));
        previous.refresh();
        let plan = previous.resume().unwrap();
        let kept = &plan.entries()[0];
        assert!(kept.prior_outcomes);
        assert!(!plan.entries()[1].prior_outcomes);
        assert!(Arc::ptr_eq(
            kept.outcomes.as_ref().unwrap(),
            previous.entries[0].outcomes.as_ref().unwrap(),
        ));
    }

    #[test]
    fn retry_replaces_skip_details_with_current_names_or_clears_them() {
        let plan = skipped().retry_skipped().unwrap();
        let mut cleared = plan.entries()[0].clone();
        let mut renamed = cleared.clone();
        cleared.record(Mode::Extract, delivered(json!({"files": 1})));
        assert!(cleared.outcomes().is_none());
        assert_eq!((cleared.written, cleared.skipped), (Some(3), 0));

        renamed.record(
            Mode::Extract,
            delivered(json!({
                "files": 1, "renamed": 1,
                "renamed_paths": [{"from": "a.txt", "to": "a (2).txt"}]
            })),
        );
        assert!(!renamed.prior_outcomes);
        let receipt = renamed.outcomes().unwrap();
        assert!(receipt.get("skipped_paths").is_none());
        assert_eq!(receipt["renamed_paths"][0]["to"], "a (2).txt");
        assert_eq!(
            (renamed.written, renamed.skipped, renamed.renamed),
            (Some(3), 0, 1)
        );
    }
}
