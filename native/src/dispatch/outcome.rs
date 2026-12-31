//! Interpret optional report fields at the native boundary. A successful
//! worker exit can still mean retained originals, skipped entries or a write
//! whose integrity was only confirmed for individual rescued members.
use serde_json::Value;
mod atime;
mod skips;
pub use atime::AtimeWarning;
pub use skips::{Skipped, skipped};

fn positive(v: &Value, key: &str) -> bool {
    v[key].as_u64().is_some_and(|n| n != 0)
}

fn atime_incomplete(report: &Value) -> bool {
    positive(report, "unavailable_handles")
        || positive(report, "unconfirmed_sources")
        || report["backend_best_effort"] == true
}

pub fn atime_warning(report: &Value) -> Option<String> {
    let data = &report["input_atime"];
    if !atime_incomplete(data) {
        return None;
    }
    let mut warning = match data["summary"].as_str().filter(|s| !s.trim().is_empty()) {
        Some(summary) => summary.to_owned(),
        None if positive(data, "unavailable_handles") => {
            let count = &data["unavailable_handles"];
            match data["applied_handles"].as_u64() {
                Some(n) => format!("来源访问时间保护已对 {n} 个读取句柄启用，{count} 个未能启用。"),
                None => format!("有 {count} 个读取句柄未能启用来源访问时间保护。"),
            }
        }
        None => "输入文件的访问时间保护未能全部确认。".to_owned(),
    };
    if data["backend_best_effort"] == true && !warning.contains("外部引擎") {
        warning.push_str("  外部引擎仅尽力保护，无法逐项确认。");
    }
    if let Some(count) = data["unconfirmed_sources"].as_u64().filter(|&n| n > 0) {
        warning.push_str(&format!("  有 {count} 个来源未能逐项确认。"));
    }
    Some(warning)
}

pub fn partial(v: &Value) -> bool {
    v["partial"] == true
        || v["complete"] == false
        || v["valid"] == false
        || v["archive_verified"] == false
        || positive(v, "skipped")
        || [
            "publish_error",
            "recycle_error",
            "password_book_error",
            "recovery_warning",
        ]
        .iter()
        .any(|&key| v[key].as_str().is_some_and(|s| !s.is_empty()))
        || [
            "retained_originals",
            "retained_sources",
            "metadata_not_merged",
            // ZIP repair reports rejected local records as a list instead
            // of a numeric file count. A readable output can be partial.
            "skipped",
        ]
        .iter()
        .any(|&key| v[key].as_array().is_some_and(|items| !items.is_empty()))
        || atime_incomplete(&v["input_atime"])
}

pub fn status(v: &Value, expected_recycle: bool) -> &'static str {
    if v["session_closed"] == true {
        "已结束"
    } else if v["finished"] == false {
        "需处理"
    } else if (expected_recycle && v["recycled"] != true) || partial(v) {
        "部分完成"
    } else {
        "已完成"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn incomplete_success_is_not_an_automatic_close_candidate() {
        for value in [
            json!({"archive_verified":false, "files":2}),
            json!({"retained_originals":["a.zip"], "recycled_sources":1}),
            json!({"metadata_not_merged":["folder"]}),
            json!({"retained_sources":["a"]}),
            json!({"publish_error":"无法发布"}),
            json!({"password_book_error":"无法保存"}),
            json!({"saved":true, "recovery_warning":"登记失败"}),
            json!({"valid":false}),
            json!({"skipped":1}),
            json!({"recovered":["safe.txt"],"skipped":["offset 81: size or CRC mismatch"]}),
        ] {
            assert_eq!(status(&value, false), "部分完成");
        }
        assert_eq!(status(&json!({"files":5}), true), "部分完成");
        assert_eq!(status(&json!({"files":5,"recycled":true}), true), "已完成");
        assert_eq!(
            status(
                &json!({"files":5,"retained_originals":[],"skipped":0}),
                false
            ),
            "已完成"
        );
    }
    #[test]
    fn pending_and_closed_sessions_take_precedence() {
        assert_eq!(
            status(&json!({"partial":true,"finished":false}), false),
            "需处理"
        );
        assert_eq!(
            status(&json!({"session_closed":true,"finished":false}), false),
            "已结束"
        );
    }
    #[test]
    fn reports_best_effort_and_counts_without_claiming_directory_coverage() {
        let report = json!({"input_atime":{"unconfirmed_sources":3,"summary":"已尝试保护"}});
        assert!(partial(&report));
        assert!(atime_warning(&report).unwrap().contains("3 个来源"));
        assert!(partial(
            &json!({"input_atime":{"backend_best_effort":true}})
        ));
        assert!(!partial(
            &json!({"input_atime":{"applied_handles":12,"directory_enumeration_covered":false}})
        ));
    }
}
