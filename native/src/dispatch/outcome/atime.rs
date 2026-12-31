//! Keep source-specific explanations out of status text and notifications.
//! The engine may report several handles for the same input.
use super::atime_warning;
use serde_json::Value;
use std::{collections::BTreeSet, fmt};

// Mirrors the per-operation limit in qzip-rs/src/source_access.rs.
const MAX_RECORDS: usize = 64;

pub struct AtimeWarning {
    pub summary: String,
    pub reasons: Vec<(String, &'static str)>,
    pub omitted: u64,
}

impl fmt::Debug for AtimeWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AtimeWarning")
            .field("reasons", &self.reasons.len())
            .field("omitted", &self.omitted)
            .finish_non_exhaustive()
    }
}

impl AtimeWarning {
    pub fn from_report(report: &Value) -> Option<Self> {
        let summary = atime_warning(report)?;
        let data = &report["input_atime"];
        let rows = data["warnings"].as_array().map_or(&[][..], Vec::as_slice);
        let omitted = data["omitted_warnings"]
            .as_u64()
            .unwrap_or_default()
            .saturating_add(rows.len().saturating_sub(MAX_RECORDS) as u64);
        let mut seen = BTreeSet::new();
        let mut reasons = Vec::new();
        for row in rows.iter().take(MAX_RECORDS) {
            let source = row["source"].as_str().unwrap_or_default();
            let reason = match row["phase"].as_str() {
                Some("enhanced_open" | "enhanced_reopen") => "无法取得所需的文件权限",
                Some("suppress_updates") => "系统未能启用访问时间保护",
                Some("alternate_stream_proof") => "附加数据检查无法完整保留访问时间",
                Some("encrypted_source_proof") => "加密文件检查无法确认访问时间保护",
                _ => "无法确认访问时间保护",
            };
            if seen.insert((source, reason)) {
                reasons.push((source.to_owned(), reason));
            }
        }
        Some(Self {
            summary,
            reasons,
            omitted,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::AtimeWarning;
    use serde_json::json;

    #[test]
    fn source_reasons_are_local_to_one_result_and_preserve_counts() {
        let report = json!({
            "warnings":[{"source":"unrelated"}],
            "input_atime":{
                "applied_handles":7, "unavailable_handles":4, "unconfirmed_sources":2,
                "backend_best_effort":true,
                "warnings":[
                    {"source":"first.txt","phase":"enhanced_open"},
                    {"source":"first.txt","phase":"enhanced_reopen"},
                    {"source":"second.txt","phase":"enhanced_reopen"},
                    {"source":"first.txt","phase":"suppress_updates"},
                    {"source":"a","phase":"alternate_stream_proof"},
                    {"source":"b","phase":"encrypted_source_proof"}
                ]
            }
        });
        let warning = AtimeWarning::from_report(&report).unwrap();
        assert!(warning.summary.contains("7 个读取句柄"));
        assert!(warning.summary.contains("4 个未能启用"));
        assert!(warning.summary.contains("2 个来源"));
        assert!(warning.summary.contains("外部引擎"));
        assert!(!warning.summary.contains("first.txt"));
        assert!(!format!("{warning:?}").contains("first.txt"));
        assert_eq!(warning.reasons.len(), 5);
        assert_eq!(
            warning.reasons[0],
            ("first.txt".into(), "无法取得所需的文件权限")
        );
        assert_eq!(warning.reasons[1].0, "second.txt");
        assert_eq!(warning.reasons[2].1, "系统未能启用访问时间保护");
        assert!(warning.reasons[3].1.contains("附加数据"));
        assert!(warning.reasons[4].1.contains("加密文件"));
        assert_eq!(warning.omitted, 0);
    }

    #[test]
    fn detailed_warnings_are_bounded_and_do_not_echo_unknown_diagnostics() {
        let rows: Vec<_> = (0..66)
            .map(|i| json!({"source":format!("item-{i}"),"phase":"unknown diagnostic"}))
            .collect();
        let warning = AtimeWarning::from_report(&json!({"input_atime":{
            "unconfirmed_sources":69,"warnings":rows,"omitted_warnings":3,
            "summary":"已尝试保护。外部引擎仅尽力保护。","backend_best_effort":true
        }}))
        .unwrap();
        assert_eq!(warning.reasons.len(), 64);
        assert_eq!(warning.reasons[0].1, "无法确认访问时间保护");
        assert_eq!(warning.omitted, 5);
        assert_eq!(warning.summary.matches("外部引擎").count(), 1);
        assert!(AtimeWarning::from_report(&json!({"input_atime":{"applied_handles":2}})).is_none());
    }
}
