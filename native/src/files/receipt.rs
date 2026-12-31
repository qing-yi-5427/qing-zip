//! Reduce engine output to bounded, user-facing results on the worker.
use super::*;

mod creation;
mod published;
pub(super) use published::Published;
pub(super) use creation::{Creation, Reveal};

const NAME_CONFLICT: &str = "同名项目已存在，请换一个名称。";

/// Only fold a recognized single diagnostic. Cancellation, partial output,
/// cleanup warnings and additional receipt lines must remain in plain view.
pub(super) fn creation_guidance(message: &str) -> Option<(String, &str)> {
    let raw = message
        .strip_prefix(NAME_CONFLICT)
        .and_then(|tail| tail.strip_prefix('\n'))
        .unwrap_or(message);
    if raw.contains(['\r', '\n']) || !raw.starts_with("commit private output:") {
        return None;
    }
    let title = if raw.ends_with("(os error 80)") || raw.ends_with("(os error 183)") {
        NAME_CONFLICT.to_owned()
    } else {
        messages::guidance(raw)?
    };
    Some((title, raw))
}

// Preserve every path and partial result. Only omit standalone engine status
// lines after an acknowledged cancellation, never an arbitrary error suffix.
fn transfer_cancellation(message: &str) -> &str {
    match message {
        "operation cancelled" | "源压缩包：operation cancelled" => "请核对目标位置。",
        "准备或写入输出文件：operation cancelled" => "已停止写入，请核对目标位置。",
        _ => {
            if let Some((receipt, reason)) = message.rsplit_once('\n')
                && receipt.starts_with("已取消操作。已复制 ")
                && receipt.ends_with("\n复制项目的源仍保留。")
                && matches!(
                    reason,
                    "operation cancelled" | "准备或写入输出文件：operation cancelled"
                )
            {
                return receipt;
            }
            message
        }
    }
}

fn failure_message(reason: String, intent: &Intent) -> String {
    if reason.starts_with("destination exists: ") {
        // Keep the engine's path, counts and any partial-publication warnings.
        return format!("目标已有同名项目，已停止。可选择“跳过”或“保留两份”后重试。\n{reason}");
    }
    if matches!(intent, Intent::Created { .. })
        && (reason.contains("os error 80)") || reason.contains("os error 183)"))
    {
        return format!("{NAME_CONFLICT}\n{reason}");
    }
    // Match the engine diagnostic before appending output paths or details.
    // A file named “密码.txt” says nothing about encryption.
    if matches!(intent, Intent::Transfer { .. }) {
        let (archive, diagnostic) = if let Some(raw) = reason.strip_prefix("源压缩包：") {
            ("源压缩包", raw)
        } else if let Some(raw) = reason.strip_prefix("目标压缩包：") {
            ("目标压缩包", raw)
        } else {
            ("对应压缩包", reason.as_str())
        };
        if qzip_core::engine_password::password_error(diagnostic) {
            return format!("请在{archive}的“密码与文件名编码”中核对密码，再重试。\n{reason}");
        }
    }
    reason
}

fn transfer_details(value: &serde_json::Value, atime: Option<String>) -> (String, bool) {
    let (mut notes, warning) = workspace::transfer_feedback_with_atime(value, atime);
    for key in ["publish_error", "recycle_error", "password_book_error"] {
        if let Some(error) = value[key].as_str().filter(|s| !s.is_empty())
            && !notes.lines().any(|line| line == error)
        {
            if !notes.is_empty() {
                notes.push('\n');
            }
            notes.push_str(error);
        }
    }
    (notes, warning || dispatch::outcome::partial(value))
}

// Only the first line appears in the status strip. Never put a success-only
// summary there when a worker also reported incomplete or uncertain output.
fn completion_message(value: &serde_json::Value, label: &str) -> (String, bool) {
    let atime = dispatch::outcome::atime_warning(value);
    let time_issue = atime.is_some();
    let (notes, warning) = transfer_details(value, atime);
    if !warning {
        return (
            if notes.is_empty() {
                completion_summary(value, label)
            } else {
                notes
            },
            false,
        );
    }
    let count = |k: &str| value[k].as_array().map_or(0, Vec::len);
    let retained = count("retained_sources");
    let skipped = value["skipped"].as_u64().unwrap_or_default();
    let first = if value["cancelled"] == true {
        "已取消后续操作，请核对已产出的项目。".to_owned()
    } else if let Some(warning) = workspace::local_transfer_warning(value) {
        warning
    } else if let Some((_, summary)) = workspace::skipped_archive_update(value) {
        summary.to_owned()
    } else if skipped > 0 {
        format!("已跳过 {skipped} 项。")
    } else if value["partial"] == true || value["complete"] == false || count("errors") > 0 {
        "部分项目未完成，请核对来源和目标。".to_owned()
    } else if time_issue {
        "部分来源文件的访问时间保护无法逐项确认。".to_owned()
    } else {
        "操作未能全部确认，请查看详情并核对结果。".to_owned()
    };
    let mut lines = vec![first];
    let moved = value["moved"].as_u64().unwrap_or_default();
    let copied = value["copied"].as_u64();
    let folders = value["copied_directories"].as_u64().unwrap_or_default();
    let completed = moved > 0 || copied.is_some_and(|files| files > 0 || folders > 0);
    if value["summary"].as_str().is_none_or(str::is_empty) && retained == 0 && completed {
        lines.push(completion_summary(value, label));
    }
    for line in notes.lines() {
        if line != lines[0] {
            lines.push(line.to_owned());
        }
    }
    (lines.join("\n"), true)
}

// Presentation only. Preserve volume GUIDs and device namespaces verbatim.
fn published_path(raw: &str) -> String {
    caption(&published::readable_path(raw))
}

fn completion_summary(value: &serde_json::Value, label: &str) -> String {
    let files = value["copied"].as_u64();
    let folders = value["copied_directories"].as_u64().unwrap_or_default();
    let moved = value["moved"].as_u64().unwrap_or_default();
    if moved > 0 {
        return format!("已移动 {moved} 项。");
    }
    if let Some(files) = files.filter(|_| folders == 0) {
        let action = if label == "解压到另一侧" {
            "解压"
        } else {
            "复制"
        };
        if files == 1
            && value["skipped"] == 0
            && matches!(label, "解压到另一侧" | "复制文件")
            && let Some(path) = value["published_file"].as_str()
            && std::path::Path::new(path).is_absolute()
            && !leaf(path).is_empty()
        {
            return format!(
                "已{action} 1 个文件。  {}\n保存到  {}",
                caption(leaf(path)),
                published_path(path)
            );
        }
        return format!("已{action} {files} 个文件。");
    }
    if let Some(files) = files {
        return format!("已处理 {files} 个文件和 {folders} 个文件夹。");
    }
    if value["removed"] == true {
        return "已清除链接数据，原项目已保留。".into();
    }
    if let Some(path) = value["path"]
        .as_str()
        .filter(|_| label.starts_with("新建") || label == "创建链接")
    {
        return format!("已创建 {}。", caption(leaf(path)));
    }
    format!("{label}完成。")
}

// Compare path components in memory. Never reopen the destination or infer
// successful publication from a matching count alone.
fn confirms_export(folder: &str, names: &[String], value: &serde_json::Value) -> bool {
    use std::path::Path;
    if names.is_empty()
        || !value["destination"]
            .as_str()
            .is_some_and(|v| workspace::same_directory(v, folder))
    {
        return false;
    }
    let Some(outputs) = value["outputs"].as_array() else {
        return false;
    };
    outputs.len() == names.len()
        && outputs.iter().zip(names).all(|(output, name)| {
            output
                .as_str()
                .is_some_and(|path| Path::new(path) == Path::new(folder).join(name))
        })
}

/// A move can return one item per selected member. Reduce the potentially
/// large JSON receipt and release its backing storage on the worker.
pub(super) enum Outcome {
    Inspected(Box<workspace::ReviewedLink>),
    Report {
        message: String,
        warning: bool,
        reveal: Option<Reveal>,
        archive_unchanged: bool,
    },
}

pub(super) fn summarize(
    intent: &Intent,
    label: &str,
    result: Result<Output, Box<dispatch::Failure>>,
) -> Result<Outcome, String> {
    match result {
        Ok(Output::Receipt(value)) => {
            if let Intent::Inspected { path } = intent {
                return serde_json::from_value::<workspace::ReviewedLink>(value)
                    .ok()
                    .filter(|link| {
                        workspace::same_directory(path, &link.path)
                            && links::complete(&link.receipt)
                    })
                    .map(|link| Outcome::Inspected(Box::new(link)))
                    .ok_or_else(|| "未收到所选链接的有效信息，请重新读取。".into());
            }
            let (message, warning) = completion_message(&value, label);
            let reveal = if let Intent::Created {
                folder,
                name,
                object,
            } = intent
            {
                if warning {
                    return Err(message);
                }
                let Some(reveal) = object.confirm(folder, name, &value) else {
                    return Err(format!(
                        "创建回执与本次操作不符，可能已有项目写入。请核对目标文件夹。\n{folder}"
                    ));
                };
                Some(reveal)
            } else if !warning {
                Published::confirmed(intent, label, &value).map(Reveal::Published)
            } else {
                None
            };
            if let Intent::Edited {
                path,
                receipt,
                clear,
            } = intent
            {
                if warning {
                    return Err(message);
                }
                let same = value["path"]
                    .as_str()
                    .is_some_and(|result| workspace::same_directory(result, path));
                let confirmed = if *clear {
                    value.get("receipt").is_some_and(serde_json::Value::is_null)
                } else {
                    serde_json::from_value::<file_workspace::LinkReceipt>(value["receipt"].clone())
                        .is_ok_and(|current| links::same_object(receipt, &current))
                };
                if !same || value["removed"].as_bool() != Some(*clear) || !confirmed {
                    return Err("回执与本次操作不符，链接状态未确认。请重新读取后核对。".into());
                }
            }
            if let Intent::Export { folder, names } = intent {
                if warning {
                    return Err(message);
                }
                if !confirms_export(folder, names, &value) {
                    return Err(format!(
                        "回执与导出清单不符，可能已有文件写入。请核对目标文件夹。\n{folder}"
                    ));
                }
            }
            // Preserve the selection only when this very archive was left
            // untouched. Fall back to invalidation on incomplete evidence.
            let archive_unchanged = matches!(
                intent,
                Intent::Transfer { moving: false, edited: Some(path), .. }
                    if value["updated"].as_str() == Some(path.as_str())
                        && matches!(workspace::skipped_archive_update(&value), Some((0, _)))
            );
            Ok(Outcome::Report {
                message,
                warning,
                reveal,
                archive_unchanged,
            })
        }
        Ok(Output::Directory(_)) => Err("此操作未收到完成回执。".into()),
        Err(error) => {
            let mut message = if error.cancelled && !error.message.starts_with("已取消") {
                "已取消操作。".into()
            } else {
                String::new()
            };
            if error.cancelled && matches!(intent, Intent::Transfer { .. }) {
                message.push_str(transfer_cancellation(&error.message));
            } else {
                message.push_str(&error.message);
            }
            let mut message = failure_message(message, intent);
            if let Some(retained) = error.progress.partial_output {
                message.push('\n');
                message.push_str(&crate::ui::messages::partial_output(&retained));
            }
            if let Some(value) = error.receipt {
                let (details, _) =
                    transfer_details(&value, dispatch::outcome::atime_warning(&value));
                if !details.is_empty() {
                    message.push('\n');
                    message.push_str(&details);
                }
            }
            Err(message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Intent, Outcome, Output, Progress, completion_message, dispatch, failure_message, summarize,
    };
    use qzip_core::engine::PartialOutput;
    use serde_json::json;

    #[test]
    fn cancelled_transfers_keep_partial_counts_and_any_extra_diagnostic() {
        use super::transfer_cancellation;
        let receipt = "已取消操作。已复制 3 个文件、0 个目录，已移动 0 项。\n复制项目的源仍保留。";
        let raw = format!("{receipt}\n准备或写入输出文件：operation cancelled");
        assert_eq!(transfer_cancellation(&raw), receipt);
        assert_eq!(
            transfer_cancellation("operation cancelled"),
            "请核对目标位置。"
        );
        for detail in [
            format!("{raw}\n临时文件清理失败"),
            format!("{receipt}\n保存失败：operation cancelled"),
            "已写入 1 个文件，其中 1 个未能确认完整性。\n待核对：operation cancelled".into(),
        ] {
            assert_eq!(transfer_cancellation(&detail), detail);
        }
    }

    #[test]
    fn render_disk_and_share_paths_without_losing_the_server_or_volume() {
        use super::published_path;
        assert_eq!(published_path(r"\\?\D:\目标\a.txt"), r"D:\目标\a.txt");
        assert_eq!(
            published_path(r"\\?\UNC\nas\share\a.txt"),
            r"\\nas\share\a.txt"
        );
        for path in [r"\\nas\share\a.txt", r"\\?\Volume{abc}\a.txt", r"D:\a.txt"] {
            assert_eq!(published_path(path), path);
        }
    }

    #[test]
    fn output_locator_requires_a_verified_copy_to_the_opposite_pane() {
        let mut request = Intent::Transfer {
            source: 1,
            description: String::new(),
            moving: false,
            edited: None,
        };
        let receipt = json!({"copied":1,"copied_directories":0,"moved":0,"skipped":0,
            "published_file":r"\\?\D:\目标\旅行 (2).txt","published_revision":"a".repeat(64)});
        let hint = super::Published::confirmed(&request, "解压到另一侧", &receipt).unwrap();
        assert_eq!(hint.pane, 0);
        assert!(hint.in_folder(r"D:\目标"));
        assert!(!hint.in_folder(r"D:\其他"));
        for key in ["copied_directories", "skipped", "moved", "copied", "published_revision"] {
            let mut changed = receipt.clone();
            changed[key] = json!(2);
            assert!(super::Published::confirmed(&request, "复制文件", &changed).is_none());
        }
        let mut batch = json!({"copied":2,"copied_directories":0,"moved":0,"skipped":0,
            "published_files":[{"path":r"D:\目标\a.txt","revision":"a".repeat(64)},
                               {"path":r"D:\目标\b.txt","revision":"b".repeat(64)}]});
        assert!(super::Published::confirmed(&request, "复制文件", &batch).is_some());
        for path in [r"D:\目标\a.txt", r"D:\其他\b.txt", "b.txt"] {
            batch["published_files"][1]["path"] = json!(path);
            assert!(super::Published::confirmed(&request, "复制文件", &batch).is_none());
        }
        if let Intent::Transfer { moving, .. } = &mut request {
            *moving = true;
        }
        assert!(super::Published::confirmed(&request, "复制文件", &receipt).is_none());
    }

    #[test]
    fn single_copy_uses_the_published_name_and_never_guesses_partial_results() {
        let mut data = json!({"copied":1,"copied_directories":0,"moved":0,"skipped":0,
            "published_file":r"D:\目标\旅行 (2).txt"});
        let (message, warning) = completion_message(&data, "解压到另一侧");
        assert!(!warning);
        assert!(message.lines().next().unwrap().contains("旅行 (2).txt"));
        assert!(message.contains(r"保存到  D:\目标\旅行 (2).txt"));
        for key in ["copied_directories", "skipped", "moved", "copied"] {
            let mut other = data.clone();
            other[key] = json!(2);
            assert!(!completion_message(&other, "复制文件").0.contains("旅行"));
        }
        data["published_file"] = json!("relative.txt");
        assert_eq!(completion_message(&data, "复制文件").0, "已复制 1 个文件。");
    }

    #[test]
    fn transfer_password_guidance_needs_a_diagnostic_and_names_the_right_archive() {
        let intent = Intent::Transfer {
            description: String::new(),
            source: 0,
            moving: false,
            edited: None,
        };
        for reason in [
            r"源压缩包：file changed: D:\wrong password.txt",
            r"目标压缩包：access denied: D:\密码\文档.zip",
            "无法写入\n待核对：password required",
            "已取消操作。源压缩包：密码错误",
        ] {
            assert_eq!(failure_message(reason.into(), &intent), reason);
        }
        for (reason, prefix) in [
            (
                "源压缩包：incorrect password or damaged encrypted archive",
                "请在源压缩包",
            ),
            (
                "目标压缩包：archive engine failed (2): ERROR: Wrong password",
                "请在目标压缩包",
            ),
            ("密码错误", "请在对应压缩包"),
        ] {
            let text = failure_message(reason.into(), &intent);
            assert!(text.starts_with(prefix) && text.ends_with(reason));
        }
    }

    #[test]
    fn collision_message_preserves_original_partial_receipt() {
        let reason = "destination exists: D:\\folder\\test.txt；已复制2个文件，复制项目的源仍保留";
        let intent = Intent::Transfer {
            description: String::new(),
            source: 0,
            moving: false,
            edited: None,
        };
        for receipt in [
            "已取消操作。已写入 1 个文件。\n待核对：D:\\password.txt",
            "已写入 1 个文件，其中 1 个未能确认完整性。\n待核对：密码.txt",
        ] {
            assert_eq!(failure_message(receipt.into(), &intent), receipt);
        }
        let message = failure_message(reason.into(), &intent);
        assert!(message.starts_with("目标已有同名项目"));
        assert!(message.ends_with(reason));
        let reason = "传输失败 (os error 183)\n已有 3 项保留";
        assert_eq!(failure_message(reason.into(), &intent), reason);
    }

    #[test]
    fn workspace_skip_receipt_shows_counts_once_and_keeps_atime_warnings() {
        for (written, committed, title) in [
            (0, false, "已跳过 2 个同名项目，压缩包未修改。"),
            (3, true, "已写入 3 项，跳过 2 个同名项目。"),
        ] {
            let value = json!({
                "updated":"target.zip", "written":written, "skipped":2, "partial":true,
                "target_committed":committed, "summary":title,
                "input_atime":{"unconfirmed_sources":1, "summary":"访问时间未确认"}
            });
            let intent = Intent::Transfer {
                description: String::new(),
                source: 1,
                moving: false,
                edited: Some("target.zip".into()),
            };
            let Ok(Outcome::Report {
                message,
                warning,
                archive_unchanged,
                ..
            }) = summarize(&intent, "添加到压缩包", Ok(Output::Receipt(value)))
            else {
                panic!("missing archive add receipt")
            };
            assert!(warning);
            assert_eq!(archive_unchanged, !committed);
            assert_eq!(message.lines().next(), Some(title));
            assert_eq!(message.matches("跳过").count(), 1);
            assert!(message.contains("访问时间未确认"));
        }
    }

    #[test]
    fn workspace_skip_receipt_never_suppresses_an_unrelated_or_uncertain_refresh() {
        let check = |moving, edited: Option<&str>, value| {
            let intent = Intent::Transfer {
                description: String::new(),
                source: 0,
                moving,
                edited: edited.map(str::to_owned),
            };
            matches!(
                summarize(&intent, "复制压缩包内容", Ok(Output::Receipt(value))),
                Ok(Outcome::Report {
                    archive_unchanged: true,
                    ..
                })
            )
        };
        let value = json!({
            "updated":"target.zip", "written":0, "skipped":2, "partial":true,
            "target_committed":false, "summary":"已跳过 2 个同名项目，压缩包未修改。"
        });
        let target = Some("target.zip");
        assert!(check(false, target, value.clone()));
        assert!(!check(true, target, value.clone()));
        assert!(!check(false, None, value.clone()));
        assert!(!check(false, Some("other.zip"), value.clone()));
        assert!(!check(false, target, json!({"updated":"target.zip"})));
        for (key, change) in [
            ("target_committed", json!(true)),
            ("target_committed", json!(null)),
            ("skipped", json!(0)),
            ("written", json!(1)),
            ("cancelled", json!(true)),
            ("publish_error", json!("发布失败")),
            ("errors", json!(["来源已发生变化"])),
        ] {
            let mut bad = value.clone();
            bad[key] = change;
            assert!(!check(false, target, bad), "{key}");
        }
    }

    #[test]
    fn cancellation_keeps_partial_output_and_retained_source_details_together() {
        let outcome = summarize(
            &Intent::Transfer {
                description: String::new(),
                source: 1,
                moving: true,
                edited: Some("archive.zip".into()),
            },
            "移动到压缩包",
            Err(Box::new(dispatch::Failure {
                cancelled: true,
                message: "部分文件已写入".into(),
                progress: Progress {
                    partial_output: Some(PartialOutput {
                        destination: r"D:\folder".into(),
                        retained: 7,
                        cleanup_incomplete: true,
                    }),
                    ..Default::default()
                },
                receipt: Some(json!({
                    "skipped": 3,
                    "items": [{"status":"uncertain", "source":"check.txt", "reason":"需要核查"}],
                })),
            })),
        );
        let Err(message) = outcome else {
            panic!("cancellation must not report success")
        };
        assert!(message.contains("已取消"));
        assert!(message.contains("部分文件已写入"));
        assert!(message.contains(r"7 项保留在 D:\folder"));
        assert!(message.contains("临时输出"));
        assert!(message.contains("check.txt · 需要核查"));
        assert!(message.contains("已跳过 3 项"));
    }

    #[test]
    fn only_known_creation_diagnostics_can_be_collapsed() {
        let intent = Intent::Created {
            folder: "target".into(),
            name: "created.txt".into(),
            object: super::Creation::Item {
                pane: 0,
                directory: false,
            },
        };
        let raw = "commit private output: 已存在 (os error 183)";
        let collision = failure_message(raw.into(), &intent);
        let (title, reason) = super::creation_guidance(&collision).unwrap();
        assert_eq!(title, super::NAME_CONFLICT);
        assert_eq!(reason, raw);
        for (code, hint) in [(80, "同名"), (5, "权限"), (112, "空间")] {
            let os = format!("commit private output: error (os error {code})");
            let (title, reason) = super::creation_guidance(&os).unwrap();
            assert!(title.contains(hint));
            assert_eq!(reason, os);
        }
        for message in [
            format!("{collision}\n已有 1 项保留"),
            format!("{collision}；临时输出仍需检查"),
            format!("已取消操作。{raw}"),
            "commit private output: unknown".to_owned(),
        ] {
            assert!(super::creation_guidance(&message).is_none());
        }
    }

    #[test]
    fn create_collision_keeps_the_reason_and_only_success_reveals_the_output() {
        let intent = Intent::Created {
            folder: "target".into(),
            name: "created.txt".into(),
            object: super::Creation::Item {
                pane: 1,
                directory: false,
            },
        };
        let original = "create (os error 183)\n已有 1 项保留";
        let error = failure_message(original.to_owned(), &intent);
        assert!(error.starts_with("同名项目已存在"));
        assert!(error.ends_with(original));
        let receipt = Ok(Output::Receipt(json!({
            "path":"target/created.txt", "name":"created.txt", "is_dir":false,
            "linked":false, "size":0, "revision":"32:0:99"
        })));
        let Ok(Outcome::Report {
            message, reveal, ..
        }) = summarize(&intent, "新建文件", receipt)
        else {
            panic!("missing ordinary file creation receipt")
        };
        let reveal = reveal.unwrap();
        assert!(reveal.for_pane(0).is_none());
        let Some(super::Reveal::Item { entry, .. }) = reveal.for_pane(1) else {
            panic!("creation must reveal only in the originating pane");
        };
        assert_eq!(entry.path, "target/created.txt");
        assert_eq!(entry.revision, "32:0:99");
        assert_eq!(entry.size, 0);
        assert!(!entry.is_dir);
        assert!(message.contains("created.txt"));
    }

    #[test]
    fn link_receipts_must_describe_the_referenced_object_and_requested_change() {
        let receipt = json!({"volume":"v","file_id":"id","tag":"t","reparse_sha256":"old"});
        let edited = |clear| Intent::Edited {
            path: "memory-link".into(),
            receipt: Box::new(serde_json::from_value(receipt.clone()).unwrap()),
            clear,
        };
        let check = |clear, value| summarize(&edited(clear), "编辑", Ok(Output::Receipt(value)));
        let mut update = json!({"path":"memory-link","removed":false,"receipt":receipt});
        update["receipt"]["reparse_sha256"] = json!("new");
        assert!(check(false, update.clone()).is_ok());
        assert!(check(true, update.clone()).is_err());
        update["receipt"]["file_id"] = json!("other");
        assert!(check(false, update).is_err());
        let clear = json!({"path":"memory-link","removed":true,"receipt":null});
        assert!(check(true, clear.clone()).is_ok());
        assert!(check(false, clear).is_err());
        assert!(check(true, json!({"path":"memory-link","removed":true})).is_err());
        assert!(
            check(
                true,
                json!({"path":"memory-link","removed":true,"receipt":{}})
            )
            .is_err()
        );
        assert!(check(true, json!({"path":"other","removed":true})).is_err());
        assert!(
            check(
                true,
                json!({"path":"memory-link","removed":true,"partial":true})
            )
            .is_err()
        );
    }

    #[test]
    fn export_receipts_require_the_destination_and_every_expected_file() {
        let intent = Intent::Export {
            folder: "memory-output".into(),
            names: vec!["a".into(), "b".into()],
        };
        let check = |value| summarize(&intent, "导出", Ok(Output::Receipt(value)));
        let mut report = json!({
            "destination":"memory-output",
            "outputs":["memory-output/a","memory-output/b"],
            "summary":"导出完成"
        });
        assert!(check(report.clone()).is_ok());
        report["partial"] = json!(true);
        assert!(check(report.clone()).is_err());
        report["partial"] = json!(false);
        report["outputs"][1] = json!("other/b");
        assert!(check(report.clone()).is_err());
        report["outputs"] = json!(["memory-output/a"]);
        assert!(check(report.clone()).is_err());
        report["destination"] = json!("other");
        report["outputs"] = json!(["memory-output/a", "memory-output/b"]);
        assert!(check(report).is_err());
    }

    #[test]
    fn warnings_are_visible_in_the_status_strip_before_opening_details() {
        let report = json!({
            "copied": 4,
            "metadata_not_merged": ["first/sub", "second/sub"],
            "input_atime": {"unconfirmed_sources": 3, "summary":"已尝试保护输入文件的访问时间"},
        });
        let (message, warning) = completion_message(&report, "复制到另一侧");
        assert!(warning);
        assert!(
            message
                .lines()
                .next()
                .unwrap()
                .contains("2 个文件夹的附加数据未合并")
        );
        for part in [
            "已复制 4 个文件",
            "first/sub",
            "second/sub",
            "已尝试保护",
            "3 个来源",
        ] {
            assert!(message.contains(part), "{message}");
        }
        let report = json!({
            "summary": "已添加 1 个文件",
            "input_atime": {"unavailable_handles": 1},
        });
        let (message, warning) = completion_message(&report, "添加到压缩包");
        assert!(warning);
        assert!(message.starts_with("部分来源文件的访问时间保护"));
        assert!(message.contains("已添加 1 个文件"));
        let complete = json!({"summary": "移动完成", "input_atime":{"applied_handles": 2}});
        assert_eq!(
            completion_message(&complete, "移动文件"),
            ("移动完成".into(), false)
        );
    }

    #[test]
    fn successful_exit_with_an_incomplete_receipt_is_never_an_unqualified_success() {
        for value in [
            json!({"valid": false}),
            json!({"archive_verified": false}),
            json!({"complete": false}),
            json!({"cancelled": true, "summary":"已保存部分内容"}),
            json!({"publish_error":"写入失败"}),
            json!({"retained_sources":["saved.txt"],"metadata_not_merged":["dir"]}),
        ] {
            let (message, warning) = completion_message(&value, "移动文件");
            assert!(warning);
            assert!(!message.is_empty());
            assert!(!message.starts_with("移动文件完成"));
            if value["publish_error"].is_string() {
                assert!(message.contains("写入失败"));
            }
            if value["retained_sources"].is_array() {
                assert!(message.contains("saved.txt") && message.contains("dir"));
            }
        }
    }

    #[test]
    fn mixed_skip_receipts_keep_success_counts_without_repeating_retained_moves() {
        let mut result = json!({"copied":0,"copied_directories":0,"skipped":1,"moved":2});
        let (text, warning) = completion_message(&result, "移动文件");
        assert!(warning);
        assert_eq!(text, "已跳过 1 项。\n已移动 2 项。");
        result["retained_sources"] = json!(["a"]);
        let (text, _) = completion_message(&result, "移动文件");
        assert_eq!(text.matches("已移动 2 项").count(), 1);
        result["retained_sources"] = json!([]);
        result["moved"] = json!(0);
        assert_eq!(completion_message(&result, "移动文件").0, "已跳过 1 项。");
        result["copied_directories"] = json!(2);
        assert_eq!(
            completion_message(&result, "复制文件").0,
            "已跳过 1 项。\n已处理 0 个文件和 2 个文件夹。"
        );
    }

    #[test]
    fn success_never_hides_retained_or_skipped_sources() {
        let value = json!({"copied":2,"skipped":1,"moved":1,"retained_sources":["a"],"retained_reasons":["无法移除来源"]});
        let (summary, warning) = completion_message(&value, "移动文件");
        assert!(warning);
        assert!(summary.contains("无法移除来源"));
        assert!(summary.contains("跳过 1 项"));
        let value = json!({"copied":1,"copied_directories":0,"moved":0});
        assert_eq!(
            completion_message(&value, "解压到另一侧"),
            ("已解压 1 个文件。".into(), false)
        );
    }
}
