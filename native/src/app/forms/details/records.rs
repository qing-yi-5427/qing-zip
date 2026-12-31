//! A resumable job already has a table of actionable nodes. Its output
//! records belong to a separate, read-only sheet. Both views and the
//! background copy share the original receipt, never a rebuilt destination.
use super::*;
use std::fmt::Write as _;

const GROUPS: [(&str, &str); 7] = [
    ("retained_archives", "保留内包"),
    ("retained_matching_files", "同名保留"),
    ("protected_archives", "保持完整"),
    ("retained_originals", "保留原包"),
    ("uncertain_originals", "回收结果未确认"),
    ("recycled_originals", "已回收"),
    ("outputs", "输出"),
];

pub(in crate::app::forms) enum Records {
    Inline(Arc<Value>),
    Separate(Arc<Value>),
}

impl Records {
    pub(in crate::app::forms) fn inline_rows(&self) -> Option<RecordRows<'_>> {
        match self {
            Self::Inline(v) => Some(RecordRows::new(v)),
            Self::Separate(_) => None,
        }
    }

    pub(super) fn source(&self) -> &Arc<Value> {
        match self {
            Self::Inline(v) | Self::Separate(v) => v,
        }
    }

    pub(super) fn current(form: &Form, receipt: &Arc<Value>) -> bool {
        form.extraction_receipt
            .as_ref()
            .is_none_or(|records| Arc::ptr_eq(records.source(), receipt))
    }
}

pub(in crate::app::forms) struct RecordRows<'a> {
    receipt: &'a Value,
    exceptions: ExtractionRows<'a>,
}

impl<'a> RecordRows<'a> {
    pub(super) fn new(receipt: &'a Value) -> Self {
        Self {
            receipt,
            exceptions: ExtractionRows::new(receipt),
        }
    }

    fn group(&self, key: &str) -> &'a [Value] {
        self.receipt[key].as_array().map_or(&[], Vec::as_slice)
    }

    // The live table is actionable. Only closed snapshots include its nodes
    // in the read-only record list and the background export.
    fn prior_nodes(&self) -> &'a [Value] {
        if self.receipt["session_closed"] == true {
            self.group("pending")
        } else {
            &[]
        }
    }

    fn prior_row(node: &Value) -> (String, String) {
        let (name, detail) = continuation::pending_row(node);
        let label = node["source"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| caption(leaf(s)))
            .unwrap_or(name);
        (
            format!("当时待处理    {label}"),
            format!("当时的原因    {detail}"),
        )
    }

    pub(in crate::app::forms) fn len(&self) -> usize {
        self.exceptions.len()
            + self.prior_nodes().len()
            + GROUPS
                .iter()
                .map(|(key, _)| self.group(key).len())
                .sum::<usize>()
    }

    fn named(&self, key: &str, label: &str, index: usize, value: &Value) -> (String, String) {
        let label = if key == "retained_archives" {
            match self.receipt["retained_root_indices"].as_array() {
                // Older receipts only recorded a display path, with no depth.
                None => "保留压缩包",
                Some(roots) => match roots
                    .binary_search_by_key(&(index as u64), |row| row.as_u64().unwrap_or(u64::MAX))
                {
                    Ok(_) => "保留原包",
                    Err(_) => label,
                },
            }
        } else {
            label
        };
        let path = value.as_str().unwrap_or("未记录位置");
        (format!("{label}    {}", caption(leaf(path))), caption(path))
    }

    pub(in crate::app::forms) fn row(&self, mut index: usize) -> Option<(String, String)> {
        let nodes = self.prior_nodes();
        if let Some(node) = nodes.get(index) {
            return Some(Self::prior_row(node));
        }
        index -= nodes.len();
        for (key, label) in GROUPS {
            let group = self.group(key);
            if let Some(value) = group.get(index) {
                return Some(self.named(key, label, index, value));
            }
            index -= group.len();
        }
        self.exceptions.row(index)
    }

    pub(super) fn append_to(&self, text: &mut String, pending_at: Option<usize>) {
        // The caller reserves the original table position. Single-node
        // sheets already have that node in a pair and a note, not a table.
        if let Some(offset) = pending_at {
            let after = text.split_off(offset);
            for node in self.group("pending") {
                let (name, reason) = continuation::pending_row(node);
                let _ = write!(text, "\r\n{name}\r\n{}", reason.replace('\n', "\r\n"));
            }
            text.push_str(&after);
        } else {
            for node in self.prior_nodes() {
                let (title, detail) = Self::prior_row(node);
                let _ = write!(text, "\r\n{title}\r\n{}", detail.replace('\n', "\r\n"));
            }
        }
        for (key, label) in GROUPS {
            for (index, value) in self.group(key).iter().enumerate() {
                let (title, path) = self.named(key, label, index, value);
                let _ = write!(text, "\r\n{title}\r\n{path}");
            }
        }
        self.exceptions.append_to(text);
    }
}

pub(super) fn attach(form: &mut Form, receipt: &Arc<Value>, separate: bool) {
    let n = RecordRows::new(receipt).len();
    if separate {
        form.extraction_receipt = Some(Records::Separate(Arc::clone(receipt)));
        if n > 0 {
            form.button(Action::Dialog("deep-records"), "查看输出与保留明细", "list");
        }
    } else if n > 0 {
        form.extraction_receipt = Some(Records::Inline(Arc::clone(receipt)));
        form.add(Part::Table(RowText::Report));
    }
}

impl Work {
    pub(super) fn show_records(
        &mut self,
        receipt: Arc<Value>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let count = RecordRows::new(&receipt).len();
        if count == 0 {
            return Err("没有可显示的明细。".into());
        }
        let saved = self.ax.save_focus(w, cx);
        let mut child = self.form(FormType::DeepRecords(saved), "输出与保留明细", "");
        child.width = 644.;
        child.pair("记录", format!("{count} 项"));
        child.extraction_receipt = Some(Records::Inline(receipt));
        child.add(Part::Table(RowText::Report));
        child.selected = Some(0);
        self.show(child, w, cx);
        Ok(())
    }
}

pub(super) fn historical(operation: &str, v: &Value) -> bool {
    v["session_closed"] == true && operation != "deep-discard"
}

// A superseded snapshot still owns its evidence, not the next action.
// Copying details uses the very same lines as the visible sheet.
pub(super) fn summary(form: &mut Form, v: &Value, historical: bool) {
    if historical {
        form.note("此任务已续接。以下为当时的记录，最新结果请查看后续任务。");
        if let Some(nodes) = v["pending"].as_array().filter(|nodes| !nodes.is_empty()) {
            form.pair("当时待处理", format!("{} 项", nodes.len()));
        }
        if v["recovery_registration_failed"] == true {
            form.warn("当时未能登记恢复副本。");
        }
        if let Some(reason) = v["pause_reason"].as_str() {
            form.pair("当时中断原因", caption(reason));
        }
    } else if let Some(summary) = v["summary"].as_str() {
        form.text(summary);
    }
}

// Discard is the final owner of the deliberately retained recovery folder.
// A previous attempt is history, even if another job reuses that location.
pub(super) fn recovery<'a>(operation: &str, v: &'a Value) -> Option<(&'a str, bool)> {
    let path = v["recovery_path"]
        .as_str()
        .filter(|path| !path.is_empty())?;
    Some((path, !historical(operation, v)))
}

#[cfg(test)]
mod tests;
