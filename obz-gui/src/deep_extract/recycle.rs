//! Group results by what can be proven for each original after publication.
use serde_json::Value;
use std::path::Path;

#[derive(Default)]
pub(super) struct Receipt {
    pub(super) recycled: Vec<String>,
    pub(super) retained: Vec<String>,
    uncertain: Vec<String>,
    warnings: Vec<String>,
}

impl Receipt {
    /// The operation stopped before any receiver was invoked.
    pub(super) fn withheld(originals: Vec<String>, reason: String) -> Self {
        Self {
            retained: originals,
            warnings: vec![reason],
            ..Default::default()
        }
    }

    pub(super) fn record(
        &mut self,
        path: &Path,
        outcome: Result<(), String>,
        still_original: impl FnOnce() -> bool,
    ) {
        let path = path.to_string_lossy().into_owned();
        match outcome {
            Ok(()) => self.recycled.push(path),
            Err(error) => {
                self.warnings.push(format!("{path}：{error}"));
                if still_original() {
                    self.retained.push(path);
                } else {
                    self.uncertain.push(path);
                }
            }
        }
    }

    pub(super) fn describe(&self, summary: &mut String, files: usize) {
        if !self.recycled.is_empty() {
            *summary = format!(
                "深度解压已保存 {files} 个文件，{} 个原压缩包已移入回收站。",
                self.recycled.len()
            );
        } else if !self.uncertain.is_empty() {
            // The engine reports the state before a shell handoff. When
            // none succeeded, a failed handoff can still leave an original
            // unaccounted for. Only the verified subset below was retained.
            *summary = format!("深度解压已保存 {files} 个文件。");
        }
        if !self.retained.is_empty() {
            summary.push_str(&format!("\n{} 个原压缩包已保留。", self.retained.len()));
        }
        if !self.uncertain.is_empty() {
            summary.push_str(&format!(
                "\n{} 个原压缩包的回收结果未确认，请检查原位置和回收站。",
                self.uncertain.len()
            ));
        }
        for warning in &self.warnings {
            summary.push('\n');
            summary.push_str(warning);
        }
    }

    pub(super) fn append(self, result: &mut Value) {
        result["recycled_sources"] = self.recycled.len().into();
        result["recycled_originals"] = self.recycled.into();
        result["retained_originals"] = self.retained.into();
        if !self.uncertain.is_empty() {
            result["uncertain_originals"] = self.uncertain.into();
            result["recycle_uncertain"] = true.into();
        }
        if !self.warnings.is_empty() {
            result["recycle_error"] = self.warnings.join("\n").into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_handoff_does_not_inherit_the_pre_handoff_retention_claim() {
        let mut receipt = Receipt::default();
        receipt.record(Path::new("only.zip"), Err("unknown".into()), || false);
        let mut summary = String::from("深度解压完成，已保存 2 个文件；原压缩包已保留。");
        receipt.describe(&mut summary, 2);
        assert!(summary.starts_with("深度解压已保存 2 个文件。"));
        assert!(summary.contains("1 个原压缩包的回收结果未确认"));
        assert!(!summary.contains("已保留"));
        assert!(!summary.contains("已移入回收站"));
        let mut result = json!({});
        receipt.append(&mut result);
        assert_eq!(result["recycle_uncertain"], true);
        assert_eq!(result["retained_originals"], json!([]));
        assert_eq!(result["uncertain_originals"], json!(["only.zip"]));
        assert_eq!(result["recycled_sources"], 0);
    }

    #[test]
    fn unconfirmed_and_confirmed_retention_without_any_success_stay_distinct() {
        let mut receipt = Receipt::default();
        receipt.record(Path::new("still.zip"), Err("refused".into()), || true);
        receipt.record(Path::new("unknown.zip"), Err("unknown".into()), || false);
        let mut summary = String::from("深度解压完成，已保存 4 个文件；原压缩包已保留。");
        receipt.describe(&mut summary, 4);
        assert_eq!(summary.matches("已保留").count(), 1);
        assert!(summary.contains("1 个原压缩包已保留。"));
        assert!(summary.contains("1 个原压缩包的回收结果未确认"));
        assert!(summary.contains("still.zip"));
        assert!(summary.contains("unknown.zip"));
    }

    #[test]
    fn mixed_results_only_claim_retention_for_the_original_identity() {
        let mut receipt = Receipt::default();
        receipt.record(Path::new("first.zip"), Ok(()), || {
            panic!("no second probe on success")
        });
        receipt.record(Path::new("second.zip"), Err("refused".into()), || true);
        receipt.record(Path::new("third.zip"), Err("unknown".into()), || false);
        let mut summary = String::new();
        receipt.describe(&mut summary, 3);
        let mut result = json!({"files": 3});
        receipt.append(&mut result);
        assert_eq!(result["files"], 3);
        assert_eq!(result["recycled_sources"], 1);
        assert_eq!(result["recycled_originals"], json!(["first.zip"]));
        assert_eq!(result["retained_originals"], json!(["second.zip"]));
        assert_eq!(result["uncertain_originals"], json!(["third.zip"]));
        assert_eq!(result["recycle_uncertain"], true);
        assert!(result["recycle_error"]
            .as_str()
            .unwrap()
            .contains("unknown"));
        assert!(summary.contains("1 个原压缩包已保留"));
        assert!(summary.contains("1 个原压缩包的回收结果未确认"));
    }

    #[test]
    fn preflight_refusal_never_reports_a_handoff() {
        let receipt = Receipt::withheld(vec!["a.zip".into(), "b.zip".into()], "cancelled".into());
        let mut result = json!({});
        receipt.append(&mut result);
        assert_eq!(result["recycled_sources"], 0);
        assert_eq!(result["recycled_originals"], json!([]));
        assert_eq!(result["retained_originals"], json!(["a.zip", "b.zip"]));
        assert_eq!(result["recycle_error"], "cancelled");
        assert!(result.get("recycle_uncertain").is_none());
        assert!(result.get("uncertain_originals").is_none());
    }
}
