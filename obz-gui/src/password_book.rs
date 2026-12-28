use obz_core::operations::Request;
use obz_core::services::{Vault, VaultLabel};
use std::path::Path;

pub fn track_extraction(request: &mut Request) {
    if (request.operation == "extract"
        && (request.options.password.is_some() || request.password_id.is_some()))
        || matches!(request.operation.as_str(), "deep-extract" | "deep-resume")
    {
        request.options.extraction_password_use = Some(Default::default());
    }
}

fn vault() -> Result<Vault, String> {
    Vault::open(Vault::default_path()?).map_err(|_| "无法打开本机密码本".into())
}

pub(crate) fn saved() -> Result<Vec<(String, String)>, String> {
    vault()?
        .saved_archive_passwords()
        .map_err(|_| "无法读取本机密码本，请手动输入密码。".into())
}

/// Retry only a read or an extraction that has not published any output.
/// Explicit input wins. Revoke unencrypted verification leases before
/// supplying a password, just as a manually supplied password would.
pub(crate) fn try_saved<T>(
    request: Request,
    control: &obz_core::engine::JobControl,
    load: impl FnOnce() -> Result<Vec<(String, String)>, String>,
    mut run: impl FnMut(Request) -> Result<T, String>,
) -> Result<(T, Option<String>), String> {
    use obz_core::engine_password::password_error;
    use std::sync::atomic::Ordering;
    if request.options.password.is_some()
        || request.password_id.is_some()
        || !matches!(
            request.operation.as_str(),
            "list" | "extract" | "nested-open" | "test" | "preview"
        )
    {
        return run(request).map(|value| (value, None));
    }
    let mut retry = request;
    let first = match run(retry.clone()) {
        Ok(value) => return Ok((value, None)),
        Err(error) if password_error(&error) && control.snapshot().partial_output.is_none() => {
            error
        }
        Err(error) => return Err(error),
    };
    let check = || {
        if control.cancelled.load(Ordering::SeqCst) {
            Err("operation cancelled".to_owned())
        } else {
            Ok(())
        }
    };
    check()?;
    let entries = load()?;
    if entries.is_empty() {
        return Err(first);
    }
    crate::verification::revoke_idle();
    retry.options.verification_reuse = None;
    retry.options.verification_capture = None;
    // The password-free directory read already failed. Avoid repeating
    // that read for each record and never re-save an automatic match.
    retry.detect_header_encryption = false;
    retry.options.extraction_password_use = None;
    for (id, password) in entries {
        check()?;
        retry.options.password = Some(password);
        match run(retry.clone()) {
            Ok(value) => return Ok((value, Some(id))),
            Err(error) if password_error(&error) && control.snapshot().partial_output.is_none() => {
            }
            Err(error) => return Err(error),
        }
    }
    check()?;
    Err("密码本中没有匹配的密码，请手动输入密码。".into())
}

pub fn remember<'a>(passwords: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<(), String> {
    let mut entries = passwords.into_iter().peekable();
    if entries.peek().is_none() {
        return Ok(());
    }
    vault()?
        .remember_extraction_passwords(entries.map(|(path, password)| {
            let label = Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            (label, password)
        }))
        .map_err(|_| "无法保存解压密码".into())
}

#[tauri::command]
pub async fn password_book_list() -> Result<Vec<VaultLabel>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        vault()?
            .password_book_entries()
            .map_err(|_| "无法读取本机密码本".into())
    })
    .await
    .map_err(|_| "无法读取本机密码本".to_owned())?
}

#[tauri::command]
pub async fn password_book_get(id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        vault()?
            .password_book_password(&id)
            .map_err(|_| "无法读取这条密码".into())
    })
    .await
    .map_err(|_| "无法读取这条密码".to_owned())?
}

#[tauri::command]
pub async fn password_book_save(label: String, password: String) -> Result<VaultLabel, String> {
    if password.is_empty() {
        return Err("请输入密码".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        vault()?
            .save_password_book_entry(&label, &password)
            .map_err(|_| "无法保存这条密码".into())
    })
    .await
    .map_err(|_| "无法保存这条密码".to_owned())?
}

#[tauri::command]
pub async fn password_book_delete(id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        vault()?
            .remove_password_book_entry(&id)
            .map(|_| ())
            .map_err(|_| "无法删除这条密码".into())
    })
    .await
    .map_err(|_| "无法删除这条密码".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use obz_core::engine::{JobControl, PartialOutput};

    fn extract() -> Request {
        Request {
            operation: "extract".into(),
            ..Default::default()
        }
    }

    #[test]
    fn book_snapshot_follows_picker_order_and_preserves_exact_values() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("passwords.dpapi");
        let vault = Vault::open(&file).unwrap();
        vault.put("old", "旧记录", "exact").unwrap();
        vault.put("bad", "legacy", "invalid\nentry").unwrap();
        vault.put("empty", "legacy", "").unwrap();
        vault.put("spaces", "空格", " exact ").unwrap();
        vault
            .remember_extraction_passwords([("one.zip", "automatic")])
            .unwrap();
        vault.put("new", "新记录", "exact").unwrap();
        let before = std::fs::read(&file).unwrap();
        let entries = vault.saved_archive_passwords().unwrap();
        assert_eq!(
            entries.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(),
            ["exact", "automatic", " exact "]
        );
        assert_eq!(entries[0].0, "new");
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }

    #[test]
    fn book_runs_only_for_an_eligible_password_prompt_without_prior_output() {
        for case in [
            "ordinary", "manual", "id", "write", "conflict", "partial", "cancel",
        ] {
            let control = JobControl::new();
            let mut request = extract();
            match case {
                "manual" => request.options.password = Some("typed".into()),
                "id" => request.password_id = Some("picked".into()),
                "write" => request.operation = "create".into(),
                _ => {}
            }
            let mut calls = 0;
            let result = try_saved(
                request,
                &control,
                || panic!("unexpected book read: {case}"),
                |_| {
                    calls += 1;
                    match case {
                        "ordinary" => return Ok(()),
                        "conflict" => {
                            return Err("destination already exists: wrong password.txt".into())
                        }
                        "partial" => {
                            control.progress.lock().unwrap().partial_output = Some(PartialOutput {
                                destination: "test".into(),
                                retained: 1,
                                cleanup_incomplete: false,
                            })
                        }
                        "cancel" => control.cancel(),
                        _ => {}
                    }
                    Err("password required".into())
                },
            );
            assert_eq!(calls, 1, "{case}");
            assert_eq!(result.is_ok(), case == "ordinary", "{case}");
        }
    }

    #[test]
    fn book_stops_on_success_cancellation_and_other_errors() {
        for outcome in ["match", "cancel", "damaged", "none"] {
            let control = JobControl::new();
            let mut calls = 0;
            let result = try_saved(
                extract(),
                &control,
                || {
                    Ok(vec![
                        ("x".into(), "first".into()),
                        ("y".into(), "next".into()),
                        ("z".into(), "last".into()),
                    ])
                },
                |request| {
                    calls += 1;
                    let Some(value) = request.options.password else {
                        return Err("password required".into());
                    };
                    assert!(request.options.extraction_password_use.is_none());
                    if value == "next" {
                        match outcome {
                            "match" => return Ok(42),
                            "cancel" => control.cancel(),
                            "damaged" => return Err("archive CRC verification failed".into()),
                            _ => {}
                        }
                    }
                    Err("wrong password".into())
                },
            );
            assert_eq!(calls, if outcome == "none" { 4 } else { 3 });
            match outcome {
                "match" => assert_eq!(result.unwrap(), (42, Some("y".into()))),
                "cancel" => assert_eq!(result.unwrap_err(), "operation cancelled"),
                "damaged" => assert_eq!(result.unwrap_err(), "archive CRC verification failed"),
                _ => assert!(result.unwrap_err().contains("手动输入密码")),
            }
        }
    }
}
