//! Paths for exceptions reported by a finished extraction. The worker
//! records paths in the same order as skipped members. Keep borrowed
//! slices so opening a receipt with many conflicts costs no list copy.
use super::{caption, leaf};
use serde_json::Value;
use std::fmt::Write as _;

pub struct ExtractionRows<'a> {
    paths: &'a [Value],
    members: &'a [Value],
    renamed: &'a [Value],
}

impl<'a> ExtractionRows<'a> {
    pub fn new(v: &'a Value) -> Self {
        let array = |key: &str| v[key].as_array().map_or(&[][..], Vec::as_slice);
        Self {
            paths: array("skipped_paths"),
            members: array("skipped_members"),
            renamed: array("renamed_paths"),
        }
    }

    fn skipped(&self) -> usize {
        if self.paths.len() == self.members.len() {
            self.paths.len()
        } else {
            self.paths.len() + self.members.len()
        }
    }

    pub fn len(&self) -> usize {
        self.skipped() + self.renamed.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The first line is the actual target. Only this function inserts
    /// separators, after masking control characters in each worker field.
    pub fn row(&self, index: usize) -> Option<(String, String)> {
        if index < self.skipped() {
            let member = if self.paths.len() == self.members.len() {
                self.members.get(index)
            } else {
                index
                    .checked_sub(self.paths.len())
                    .and_then(|i| self.members.get(i))
            }
            .and_then(Value::as_str);
            let target = self.paths.get(index).and_then(Value::as_str);
            // Do not pair unrelated entries if a partial record lost items.
            let name = member.or(target);
            let kind = if self.paths.len() != self.members.len()
                && member.is_some()
                && !self.paths.is_empty()
            {
                "未关联条目"
            } else {
                "跳过条目"
            };
            let label = format!("{kind}    {}", caption(leaf(name.unwrap_or("未知条目"))));
            let detail = match (target, member) {
                (Some(path), Some(item)) => {
                    format!("{}\n包内    {}", caption(path), caption(item))
                }
                (Some(path), _) => caption(path),
                (_, Some(item)) => format!("包内    {}", caption(item)),
                _ => "没有记录位置".to_owned(),
            };
            return Some((label, detail));
        }
        let item = self.renamed.get(index - self.skipped())?;
        let to = item["to"].as_str().unwrap_or("没有记录新位置");
        let label = format!("保留两份    {}", caption(leaf(to)));
        let mut detail = caption(to);
        if let Some(from) = item["from"].as_str() {
            let _ = write!(detail, "\n原目标    {}", caption(from));
        }
        Some((label, detail))
    }

    pub fn append_to(&self, text: &mut String) {
        for i in 0..self.len() {
            if let Some((name, detail)) = self.row(i) {
                let _ = write!(text, "\r\n{name}\r\n{}", detail.replace('\n', "\r\n"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn paths_follow_the_receipt_including_smart_destinations() {
        let value = json!({
            "skipped_paths": [r"G:\docs\keep.txt"],
            "skipped_members": ["box/keep.txt"],
            "renamed_paths": [{"from": r"G:\docs\资料.txt", "to": r"G:\docs\资料 (2).txt"}]
        });
        let rows = ExtractionRows::new(&value);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows.row(0),
            Some((
                "跳过条目    keep.txt".into(),
                "G:\\docs\\keep.txt\n包内    box/keep.txt".into()
            ))
        );
        assert_eq!(
            rows.row(1),
            Some((
                "保留两份    资料 (2).txt".into(),
                "G:\\docs\\资料 (2).txt\n原目标    G:\\docs\\资料.txt".into()
            ))
        );
        assert_eq!(rows.row(2), None);
        let mut text = "处理结果".to_owned();
        rows.append_to(&mut text);
        assert!(text.contains("\r\n包内    box/keep.txt\r\n保留两份    资料 (2).txt"));
        assert!(text.ends_with("\r\n原目标    G:\\docs\\资料.txt"));
    }

    #[test]
    fn never_rebuild_incomplete_paths_or_allow_spoofed_lines() {
        let v = json!({"skipped_paths":["x\nq"], "skipped_members":["a","b\u{202e}"],
            "renamed_paths":[{"to":"y\rz","from":"u\nv"}]});
        let rows = ExtractionRows::new(&v);
        assert_eq!(rows.row(0).unwrap().1, "x�q");
        assert_eq!(rows.row(1).unwrap().1, "包内    a");
        assert_eq!(rows.row(2).unwrap().1, "包内    b�");
        assert_eq!(rows.row(3).unwrap().1, "y�z\n原目标    u�v");
        assert!(ExtractionRows::new(&Value::Null).is_empty());
    }

    #[test]
    fn large_report_borrows_rows_and_resolves_the_last_selection_directly() {
        let value = json!({"skipped_members": vec!["box/item.txt";100_000]});
        let rows = ExtractionRows::new(&value);
        assert!(std::ptr::eq(
            rows.members,
            value["skipped_members"].as_array().unwrap().as_slice()
        ));
        assert_eq!(rows.len(), 100_000);
        assert_eq!(rows.row(99_999).unwrap().1, "包内    box/item.txt");
    }
}
