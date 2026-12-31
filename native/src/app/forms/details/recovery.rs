//! Recovery has three different guarantees. A new ZIP contains verified
//! records only. Selected rescue checks only those files. RAR publishes
//! the whole volume family after an independent integrity test.
use super::{Action, Form, Job, Path, Value, caption, jobs::RecoverySource};

pub(super) fn archive<'a>(op: &str, report: &'a Value) -> Option<&'a str> {
    let target = match op {
        "repair" if !report["recovered"].as_array()?.is_empty() => report["output"].as_str()?,
        "repair-rar" if report["verified"] == true => {
            let first = report["archive"].as_str()?;
            if Path::new(first).parent()? != Path::new(report["directory"].as_str()?) {
                return None;
            }
            first
        }
        _ => return None,
    };
    let path = Path::new(target);
    (path.is_absolute() && path.file_name().is_some()).then_some(target)
}

fn skipped(raw: &str) -> (String, String) {
    // Offsets are candidates, not necessarily independent missing members.
    let reason = raw
        .strip_prefix("offset ")
        .and_then(|s| s.split_once(": "))
        .map_or(raw, |(_, why)| why);
    let what = match reason {
        "size or CRC mismatch" => "大小或 CRC 不符",
        "duplicate archive name" | "file/directory name collision" => "条目名称冲突",
        "missing or mismatched data descriptor" => "数据描述符缺失或不匹配",
        "encrypted local record requires password-aware repair" => "加密条目需要密码",
        "strong ZIP encryption repair unsupported" => "不支持此加密格式",
        "repair output exceeds byte limit" => "达到恢复大小限制",
        s if s.starts_with("compression method ") => "不支持此压缩方式",
        s if s.starts_with("truncated ") => "条目数据不完整",
        _ => "记录未通过校验",
    };
    (format!("跳过    {what}"), caption(raw))
}

fn names(report: &Value, key: &str, label: &str) -> Vec<(String, String)> {
    report[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|name| {
            let file = super::leaf(name.trim_end_matches('/'));
            (format!("{label}    {}", caption(file)), caption(name))
        })
        .collect()
}

pub(super) fn append(f: &mut Form, j: &Job) {
    let report = &j.receipt;
    let op = j.operation.as_str();
    f.pair("原包", "已保留");
    if !j.error.is_empty() {
        if j.retry.is_none() {
            match j.recovery_source {
                RecoverySource::InnerZip { .. } => {
                    f.note("内层归档会话已结束。请重新打开内层压缩包后发起修复。");
                    return;
                }
                RecoverySource::Blocked => return,
                RecoverySource::Archive => {}
            }
            let action = if op == "repair-rar" {
                "rar-job"
            } else {
                "repair-job"
            };
            f.button(Action::Dialog(action), "调整恢复设置…", "repair");
        }
        return;
    }
    let Some(first) = archive(op, report) else {
        f.warn("未能确认恢复结果，请检查保存位置。");
        return;
    };
    let (label, rows) = if op == "repair" {
        let good = names(report, "recovered", "已恢复");
        let mut rows: Vec<_> = report["skipped"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(skipped)
            .collect();
        let mut summary = format!("已恢复 {} 项", good.len());
        if !rows.is_empty() {
            // The ZIP scanner stores at most the first 1,000 rejection reasons.
            let qualifier = if rows.len() == 1000 { "至少 " } else { "" };
            summary.push_str(&format!("  ·  跳过 {qualifier}{} 条记录", rows.len()));
        }
        f.text(summary);
        f.note("新包只包含校验通过的条目。原包目录可能有缺失，请对照原始文件清单。");
        rows.extend(good);
        ("打开修复包", rows)
    } else {
        let rows = names(report, "restored", "已恢复");
        match report["method"].as_str() {
            Some("RR") => f.text("已使用 RAR 恢复记录修复副本。"),
            Some("REV") => f.text(format!("已使用 REV 恢复卷重建 {} 个分卷。", rows.len())),
            _ => {}
        }
        f.text("恢复后的完整压缩包已通过校验。");
        f.pair("入口文件", caption(super::leaf(first)));
        ("打开恢复副本", rows)
    };
    if !rows.is_empty() {
        f.table(rows);
    }
    f.shortcuts([
        (Action::Dialog("job-open"), label, "open"),
        (Action::Dialog("check-created"), "重新检查", "shield"),
    ]);
}

#[cfg(test)]
mod tests {
    use super::{archive, skipped};
    use serde_json::json;

    #[test]
    fn open_verified_family_at_its_first_volume_and_never_at_the_directory() {
        let mut report = json!({"directory":r"C:\restored","archive":r"C:\restored\book.part1.rar",
            "verified":false, "method":"REV", "restored":["book.part3.rar"]});
        assert_eq!(archive("repair-rar", &report), None);
        report["verified"] = true.into();
        assert_eq!(
            archive("repair-rar", &report),
            Some(r"C:\restored\book.part1.rar")
        );
        report["archive"] = r"C:\source\book.part1.rar".into();
        assert_eq!(archive("repair-rar", &report), None);
    }

    #[test]
    fn zip_target_requires_a_published_record_and_cannot_be_a_rescue_directory() {
        let mut v = json!({"output":r"C:\case\copy.zip","recovered":[], "complete":false});
        assert_eq!(archive("repair", &v), None);
        v["recovered"] = json!(["entry.txt"]);
        assert_eq!(archive("repair", &v), Some(r"C:\case\copy.zip"));
        assert_eq!(archive("salvage-zip", &v), None);
        let raw = "offset 127: size or CRC mismatch";
        let (label, detail) = skipped(raw);
        assert_eq!(detail, raw);
        assert!(label.contains("CRC"));
    }
}
