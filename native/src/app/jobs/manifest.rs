//! Compact representation of an already verified SHA-256 manifest.
//! Construct on a worker, then share across task history and the visible sheet.
//! Both table views and the text export use the same (original) line order.
use qing_zip::ui::caption;
use serde_json::Value;
use std::fmt::Write;

const LABELS: [&str; 5] = ["一致", "不一致", "缺失", "无法读取", "清单行无效"];
const INCOMPLETE: &str = "校验清单的结果不完整，无法确认文件状态。";

// Each entry starts with CRLF, then the row label, CRLF and an optional detail.
// Byte offsets are saved at String boundaries so indexing and toggling are O(1).
struct Line {
    start: usize,
    separator: usize,
}

pub(in crate::app) struct Manifest {
    text: String,
    all: Vec<Line>,
    problems: Vec<usize>,
    summary: String,
}

impl Manifest {
    /// Drain the bulky tree of per-row JSON objects once. Retain the engine
    /// verdict and unrelated receipt fields for the ordinary completion flow.
    pub(super) fn take(receipt: &mut Value) -> Result<Self, String> {
        let valid = receipt["valid"].as_bool().ok_or(INCOMPLETE)?;
        let Some(Value::Array(entries)) = receipt
            .as_object_mut()
            .and_then(|v| v.remove("manifest_entries"))
        else {
            return Err(INCOMPLETE.into());
        };
        if entries.is_empty() {
            return Err(INCOMPLETE.into());
        }
        let mut counts = [0usize; LABELS.len()];
        let mut text = String::with_capacity(entries.len().saturating_mul(64));
        let mut all = Vec::with_capacity(entries.len());
        let mut problems = Vec::new();
        let mut previous = 0;
        for row in entries {
            let line = row["line"]
                .as_u64()
                .filter(|&n| n > previous)
                .ok_or(INCOMPLETE)?;
            previous = line;
            let status = match row["status"].as_str() {
                Some("match") => 0,
                Some("different") => 1,
                Some("missing") => 2,
                Some("unreadable") => 3,
                Some("invalid") => 4,
                _ => return Err(INCOMPLETE.into()),
            };
            let name = match row["name"].as_str() {
                Some(value) => value,
                None if status == 4 => "",
                _ => return Err(INCOMPLETE.into()),
            };
            if status != 0 {
                problems.push(all.len());
            }
            counts[status] += 1;
            let start = text.len();
            let _ = write!(
                text,
                "\r\n第 {line} 行    {}    {}",
                LABELS[status],
                caption(name)
            );
            all.push(Line {
                start,
                separator: text.len(),
            });
            text.push_str("\r\n");
            if let Some(message) = row["message"].as_str() {
                text.push_str(&caption(message));
            } else if status == 1 {
                let expected = row["expected"].as_str().ok_or(INCOMPLETE)?;
                let actual = row["actual"].as_str().ok_or(INCOMPLETE)?;
                let _ = write!(text, "清单  {expected}    实际  {actual}");
            }
        }
        if valid != problems.is_empty() {
            return Err(INCOMPLETE.into());
        }
        let summary = LABELS
            .iter()
            .zip(counts)
            .filter(|(_, n)| *n > 0)
            .map(|(label, n)| format!("{label} {n}"))
            .collect::<Vec<_>>()
            .join("  ·  ");
        Ok(Self {
            text,
            all,
            problems,
            summary,
        })
    }

    pub(in crate::app) fn summary(&self) -> &str {
        &self.summary
    }

    pub(in crate::app) fn len(&self, only_problems: bool) -> usize {
        if only_problems {
            self.problems.len()
        } else {
            self.all.len()
        }
    }

    fn end(&self, index: usize) -> usize {
        self.all
            .get(index + 1)
            .map_or(self.text.len(), |line| line.start)
    }

    pub(in crate::app) fn row(&self, i: usize, only_problems: bool) -> Option<(&str, &str)> {
        let index = if only_problems {
            *self.problems.get(i)?
        } else {
            i
        };
        let line = self.all.get(index)?;
        Some((
            &self.text[line.start + 2..line.separator],
            &self.text[line.separator + 2..self.end(index)],
        ))
    }

    pub(in crate::app) fn append_to(&self, text: &mut String, only_problems: bool) {
        if !only_problems {
            text.push_str(&self.text);
        } else {
            for &i in &self.problems {
                text.push_str(&self.text[self.all[i].start..self.end(i)]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Manifest;
    use serde_json::json;

    #[test]
    fn visibility_and_copy_use_the_same_original_lines() {
        let mut rows = (2..=102)
            .map(|n| json!({"line":n, "name":format!("row-{n}"), "status":"match"}))
            .collect::<Vec<_>>();
        let mut clean = json!({"valid":true,"manifest_entries":rows});
        let clean = Manifest::take(&mut clean).unwrap();
        assert_eq!(clean.summary(), "一致 101");
        assert_eq!(clean.len(true), 0);
        rows.extend([
            json!({"line":104,"status":"missing","name":"缺失.txt"}),
            json!({"line":105,"status":"invalid","message":"行无效"}),
            json!({"line":107,"status":"different","name":"wrong.txt","expected":"123","actual":"345"}),
            json!({"line":108,"status":"unreadable","name":"denied.txt","message":"无法打开"}),
        ]);
        let mut receipt = json!({"valid":false,"manifest_entries":rows,"source":"sample"});
        let report = Manifest::take(&mut receipt).unwrap();
        assert_eq!(receipt, json!({"valid":false,"source":"sample"}));
        assert_eq!(
            report.summary(),
            "一致 101  ·  不一致 1  ·  缺失 1  ·  无法读取 1  ·  清单行无效 1"
        );
        assert_eq!(report.len(true), 4);
        assert_eq!(report.len(false), 105);
        assert_eq!(
            report.row(0, true).unwrap().0,
            "第 104 行    缺失    缺失.txt"
        );
        assert_eq!(report.row(1, true).unwrap().1, "行无效");
        assert_eq!(report.row(2, true).unwrap().1, "清单  123    实际  345");
        assert_eq!(report.row(3, true).unwrap().1, "无法打开");
        assert_eq!(
            report.row(100, false).unwrap().0,
            "第 102 行    一致    row-102"
        );
        for i in 0..4 {
            assert_eq!(report.row(i + 101, false), report.row(i, true));
        }
        for only in [true, false] {
            let mut copied = String::from("标题");
            report.append_to(&mut copied, only);
            let mut expected = String::from("标题");
            for i in 0..report.len(only) {
                let (title, detail) = report.row(i, only).unwrap();
                expected.push_str(&format!("\r\n{title}\r\n{detail}"));
            }
            assert_eq!(copied, expected);
            assert_eq!(report.row(report.len(only), only), None);
        }
    }

    #[test]
    fn inconsistent_or_unrecognized_reports_never_claim_success() {
        let line = json!({"line":2,"name":"a","status":"match"});
        for mut v in [
            json!({"valid":true}),
            json!({"valid":true,"manifest_entries":[]}),
            json!({"valid":true,"manifest_entries":[line,line]}),
            json!({"valid":false,"manifest_entries":[line]}),
            json!({"valid":true,"manifest_entries":[{"line":1,"status":"missing","name":"a"}]}),
            json!({"valid":false,"manifest_entries":[{"line":1,"status":"?","name":"a"}]}),
        ] {
            assert!(Manifest::take(&mut v).is_err());
        }
    }
}
