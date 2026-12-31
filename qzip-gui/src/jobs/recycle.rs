//! Keep the extraction receipt even if releasing the original is unsafe.
use super::{check_cancel, verify_completed_files, JobControl, Value};
use qzip_core::engine::ExtractionInventory;

/// Only the inventory bound to this extraction can authorize the receiver.
/// Renamed files still count. Missing, skipped or uncertain outputs do not.
pub(super) fn finish<T>(
    result: &mut Value,
    inventory: Option<&ExtractionInventory>,
    proof: Result<(T, Option<usize>), String>,
    control: &JobControl,
    submit: impl FnOnce(T) -> Result<(), String>,
) {
    let outcome = proof.and_then(|(guard, zip_entries)| {
        check_cancel(control)?;
        let completed = inventory.ok_or("未取得完整解压的文件清单，原压缩包已保留")?;
        if completed.application_container {
            return Err("检测到文档或应用程序容器，已保留原文件。".into());
        }
        if zip_entries.is_some_and(|total| completed.entries != total) {
            return Err("ZIP 目录与结束记录的项目数不匹配，原压缩包已保留".into());
        }
        if completed.files > completed.entries
            || result.get("skipped").is_some_and(|v| v.as_u64() != Some(0))
            || ["skipped_paths", "skipped_members"].iter().any(|key| {
                result
                    .get(*key)
                    .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
            })
            || ["partial", "cancelled"]
                .iter()
                .any(|key| result.get(*key).is_some_and(|v| v.as_bool() != Some(false)))
            || ["archive_verified", "finished", "complete", "valid"]
                .iter()
                .any(|key| result.get(*key).is_some_and(|v| v.as_bool() != Some(true)))
            || result.get("publish_error").is_some_and(|v| !v.is_null())
        {
            return Err("无法确认整包完整解压，原压缩包已保留。".into());
        }
        verify_completed_files(result, completed.files as u64, control)?;
        submit(guard)
    });
    result["recycled"] = Value::Bool(outcome.is_ok());
    if let Err(error) = outcome {
        // Once the shell has begun committing, a failed return is not proof
        // that the original is still present. Never claim it was preserved.
        if control.snapshot().phase == "recycling" {
            result["recycle_uncertain"] = Value::Bool(true);
        }
        result["recycle_error"] = Value::String(error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::commit_recycle;
    use serde_json::json;

    const INVENTORY: ExtractionInventory = ExtractionInventory {
        entries: 3,
        files: 2,
        application_container: false,
    };

    #[test]
    fn partial_or_inconsistent_evidence_cannot_reach_the_receiver() {
        let control = JobControl::new();
        let reject =
            |mut result: Value, inventory: Option<&ExtractionInventory>, entries: Option<usize>| {
                let before = result["files"].clone();
                finish(&mut result, inventory, Ok(((), entries)), &control, |_| {
                    panic!("an incomplete extraction was submitted")
                });
                assert_eq!(result["files"], before);
                assert_eq!(result["recycled"], false);
                assert!(result["recycle_error"].is_string());
                assert!(result.get("recycle_uncertain").is_none());
            };
        for result in [
            json!({}),
            json!({"files": 1}),
            json!({"files": 3}),
            json!({"files": 2, "skipped": 1}),
            json!({"files": 2, "skipped": null}),
            json!({"files": 2, "skipped_paths": ["a"]}),
            json!({"files": 2, "skipped_members": ["b"]}),
            json!({"files": 2, "archive_verified": false}),
            json!({"files": 2, "publish_error": "output failed"}),
            json!({"files": 2, "cancelled": true}),
            json!({"files": 2, "partial": true}),
            json!({"files": 2, "complete": false}),
            json!({"files": 2, "finished": false}),
            json!({"files": 2, "valid": false}),
        ] {
            reject(result, Some(&INVENTORY), Some(3));
        }
        reject(json!({"files": 2}), None, None);
        reject(json!({"files": 2}), Some(&INVENTORY), Some(2));
        reject(
            json!({"files": 2}),
            Some(&ExtractionInventory {
                application_container: true,
                ..INVENTORY
            }),
            Some(3),
        );
        reject(
            json!({"files": 0}),
            Some(&ExtractionInventory {
                entries: 1,
                files: 0,
                ..INVENTORY
            }),
            None,
        );
        reject(
            json!({"files": 2}),
            Some(&ExtractionInventory {
                entries: 1,
                files: 2,
                ..INVENTORY
            }),
            None,
        );
        control.cancel();
        reject(json!({"files": 2}), Some(&INVENTORY), Some(3));
    }

    #[test]
    fn only_a_confirmed_receiver_changes_the_original_status() {
        for cancel_at_commit in [false, true] {
            for accepted in [false, true] {
                let mut receipt = json!({"files": 2, "renamed": 1, "skipped": 0,
                    "skipped_members": [], "skipped_paths": [], "destination": "output"});
                let control = JobControl::new();
                let mut reached = false;
                finish(
                    &mut receipt,
                    Some(&INVENTORY),
                    Ok((7, Some(3))),
                    &control,
                    |token| {
                        assert_eq!(token, 7);
                        if cancel_at_commit {
                            control.cancel();
                        }
                        commit_recycle(&control)?;
                        reached = true;
                        if accepted {
                            Ok(())
                        } else {
                            Err("receiver failed".into())
                        }
                    },
                );
                assert_eq!(receipt["destination"], "output");
                assert_eq!(receipt["files"], 2);
                assert_eq!(reached, !cancel_at_commit);
                assert_eq!(receipt["recycled"], reached && accepted);
                assert_eq!(receipt["recycle_error"].is_string(), !reached || !accepted);
                assert_eq!(receipt["recycle_uncertain"] == true, reached && !accepted);
                assert_eq!(control.snapshot().phase == "recycling", reached);
            }
        }
    }
}
