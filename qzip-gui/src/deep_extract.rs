//! GUI-owned deep sessions survive ordinary job eviction and password dialogs.
mod recycle;
mod review;
pub use review::ReviewedSources;

use crate::{
    desktop::ArchiveRecycleGuard,
    jobs::{commit_recycle, verified_volume},
};
use qzip_core::{
    engine::{deep_extract::Session, JobControl},
    operations::{OperationResponse, Request},
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
};
struct DesktopSession {
    engine: Session,
    recycle: Option<Result<BTreeMap<PathBuf, ArchiveRecycleGuard>, String>>,
    recycle_inputs: Vec<String>,
    codepage: Option<u32>,
    closed: bool,
}
type Sessions = Mutex<BTreeMap<u64, Arc<Mutex<DesktopSession>>>>;
static SESSIONS: OnceLock<Sessions> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(1);
fn sessions() -> &'static Sessions {
    SESSIONS.get_or_init(Default::default)
}

fn acquire_sources(request: &Request) -> Result<BTreeMap<PathBuf, ArchiveRecycleGuard>, String> {
    if request.require_selection
        || !request.options.selected.is_empty()
        || request.options.overwrite == "skip"
    {
        return Err("自动回收要求完整解压且没有跳过项目".into());
    }
    let mut guards = BTreeMap::new();
    for input in &request.inputs {
        crate::nested::validate_request(
            &Request {
                path: input.clone(),
                ..Request::default()
            },
            true,
        )?;
        let mut key = PathBuf::from(input);
        if !key.is_absolute() {
            key = std::env::current_dir()
                .map_err(|e| e.to_string())?
                .join(key);
        }
        let guard =
            ArchiveRecycleGuard::acquire(input).map_err(|e| format!("{input}：{e}"))?;
        if guards.insert(key, guard).is_some() {
            return Err("输入包含重复的压缩包路径，原压缩包已保留".into());
        }
    }
    Ok(guards)
}

fn recycle_completed(
    engine: &Session,
    guards: BTreeMap<PathBuf, ArchiveRecycleGuard>,
    codepage: Option<u32>,
    control: &JobControl,
    mut recycle: impl FnMut(ArchiveRecycleGuard) -> Result<(), String>,
) -> Result<recycle::Receipt, String> {
    let confirm = engine.for_each_recyclable_root(|path, password| {
        let file = path.to_string_lossy();
        let guard = guards.get(path).ok_or("无法确认解压来源与原压缩包一致")?;
        guard.unchanged().map_err(|e| format!("{file}：{e}"))?;
        let mut request = Request {
            path: file.to_string(),
            ..Request::default()
        };
        crate::nested::validate_request(&request, true)?;
        request.options.codepage = codepage;
        if control.cancelled.load(Ordering::SeqCst) {
            return Err("任务已取消，原压缩包已保留".into());
        }
        request.options.password = password.map(str::to_owned);
        verified_volume(guard.file(), &request, control)
            .map(|_| ())
            .map_err(|e| format!("{file}：{e}"))
    });
    confirm?;
    // A new tab may have opened while a different root was being checked.
    // Commit the whole group against one session snapshot.
    let _admission = crate::nested::recycle_admission(guards.values().map(ArchiveRecycleGuard::path))?;
    commit_recycle(control)?;
    let mut receipt = recycle::Receipt::default();
    for (path, guard) in guards {
        let original = guard.preservation_check();
        receipt.record(&path, recycle(guard), original);
    }
    Ok(receipt)
}

pub(crate) fn execute(
    mut request: Request,
    recycle: bool,
    control: &JobControl,
    reviewed: Option<ReviewedSources>,
) -> Result<OperationResponse, String> {
    if request.operation == "deep-extract" {
        if request.require_selection && request.options.selected.is_empty() {
            return Err("未选择要解压的项目。".into());
        }
        if request.options.reviewed_archive.is_some() && !request.inputs.is_empty()
            && request.inputs.as_slice() != [request.path.to_owned()] {
            return Err("压缩包已变化，请重新选择。".into());
        }
    }
    if request.options.preserve_input_atime
        || request.options.update_mode != qzip_core::engine::UpdateMode::Add
    {
        return Err("深度解压不支持这些添加文件选项".into());
    }
    let (id, session) = if request.operation == "deep-extract" {
        if request.inputs.is_empty() && !request.path.is_empty() {
            request.inputs.push(request.path.clone());
        }
        let recycle = recycle.then(|| acquire_sources(&request));
        if let Some(reviewed) = reviewed {
            reviewed.verify(&request.inputs, control)?;
        }
        let mut registry = sessions().lock().map_err(|_| "深度解压会话不可用")?;
        if registry.len() >= 4 {
            return Err("已有四个待处理的深度解压会话，请先完成或结束其中一个".into());
        }
        let engine = Session::start(
            request.inputs.clone(),
            &request.dest,
            request.smart,
            request.options.clone(),
            request.deep.clone().unwrap_or_default(),
        )?;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let session = Arc::new(Mutex::new(DesktopSession {
            engine,
            recycle,
            recycle_inputs: request.inputs,
            codepage: request.options.codepage,
            closed: false,
        }));
        registry.insert(id, session.clone());
        (id, session)
    } else {
        let id = request.deep_session.ok_or("缺少深度解压会话")?;
        let session = sessions()
            .lock()
            .map_err(|_| "深度解压会话不可用")?
            .get(&id)
            .cloned()
            .ok_or("此会话已结束；已保留的恢复目录仍可直接打开")?;
        (id, session)
    };
    let mut state = session.lock().map_err(|_| "深度解压会话不可用")?;
    if state.closed {
        return Err("此会话已结束".into());
    }
    if request.operation == "deep-discard" {
        state.closed = true;
        state.recycle.take();
        let mut result = serde_json::to_value(state.engine.report()).map_err(|e| e.to_string())?;
        result["summary"] = "会话已结束；原压缩包和恢复目录已保留。".into();
        result["session_closed"] = true.into();
        result["deep_session"] = id.into();
        drop(state);
        sessions()
            .lock()
            .map_err(|_| "深度解压会话不可用")?
            .remove(&id);
        return Ok(OperationResponse::Json(result));
    }
    if request.operation == "deep-resume" {
        state.engine.verify_recovery()?;
        if !["error", "overwrite", "skip", "rename"].contains(&request.options.overwrite.as_str()) {
            return Err("同名文件处理方式无效".into());
        }
        // A paused session can relinquish its original consent, never add it.
        if !recycle || request.deep_skip || request.options.overwrite == "skip" {
            state.recycle.take();
        }
        if let Some(node) = request.deep_node {
            state.engine.resume_with_password_choice(
                node,
                request.deep_skip,
                request.options.password.take(),
                request.deep,
                request.options.extraction_password_use.is_some(),
            )?;
        }
        state.engine.retry_publication(request.options.overwrite)?;
    }
    let mut pause_reason = None;
    let mut report = match state.engine.drive(control) {
        Ok(report) => report,
        Err(error) => {
            let mut report = state.engine.report();
            report.partial = true;
            let reason = if control.cancelled.load(Ordering::SeqCst) {
                "深度解压已取消".to_owned()
            } else {
                error
            };
            report.summary = format!("{reason}；原压缩包和已校验结果已保留，可从恢复目录继续。");
            pause_reason = Some(reason);
            report
        }
    };
    for pending in &mut report.pending {
        if qzip_core::engine_password::password_error(&pending.reason) {
            pending.reason = "此压缩包需要密码，请输入密码后继续。".into();
        }
    }
    let finished = report.finished;
    let registration_failed = !finished
        && state.engine.record_recovery(request.operation == "deep-extract").is_err();
    if registration_failed {
        report.summary.push_str(" 请保留恢复目录路径，本次未能登记恢复副本。");
    }
    let cancelled = control.cancelled.load(Ordering::SeqCst);
    if state.recycle.is_some() {
        if cancelled {
            state.recycle = Some(Err("任务曾取消，原压缩包已保留".into()));
        } else if report.partial && !finished && !report.outputs.is_empty() {
            // Source locks do not protect output files after a partial publication
            // returns control to the user. Keep the originals across later retries.
            state.recycle = Some(Err("此前已部分保存结果，原压缩包已保留".into()));
        }
    }
    let mut receipt = recycle::Receipt::default();
    if finished {
        state.closed = true;
        if let Some(recycle) = state.recycle.take() {
            let outcome = match recycle {
                Ok(guards) if !report.partial && !cancelled => {
                    recycle_completed(&state.engine, guards, state.codepage, control, |guard| guard.recycle(|| Ok(())))
                }
                Ok(_) => Err("任务未完整解压，原压缩包已保留".into()),
                Err(error) => Err(error),
            };
            receipt = outcome.unwrap_or_else(|error| {
                recycle::Receipt::withheld(std::mem::take(&mut state.recycle_inputs), error)
            });
            receipt.describe(&mut report.summary, report.files);
        }
    }
    if !report.protected_archives.is_empty() {
        report.summary.push_str(&format!(
            " {} 个应用或文档容器已保持完整。",
            report.protected_archives.len()
        ));
    }
    let password_book_error = if finished && !report.partial && !control.cancelled.load(Ordering::SeqCst) {
        crate::password_book::remember(state.engine.used_passwords()).err()
    } else {
        None
    };
    let mut result = serde_json::to_value(report).map_err(|e| e.to_string())?;
    if let Some(reason) = pause_reason {
        result["pause_reason"] = reason.into();
    }
    if registration_failed {
        result["recovery_registration_failed"] = true.into();
    }
    if let Some(error) = password_book_error {
        result["password_book_error"] = error.into();
    }
    result["deep_session"] = Value::from(id);
    result["cancelled"] = control.cancelled.load(Ordering::SeqCst).into();
    result["recycle_pending"] = matches!(&state.recycle, Some(Ok(_))).into();
    receipt.append(&mut result);
    drop(state);
    if finished {
        sessions()
            .lock()
            .map_err(|_| "深度解压会话不可用")?
            .remove(&id);
    }
    Ok(OperationResponse::Json(result))
}


fn active_recovery() -> Result<BTreeMap<PathBuf, u64>, String> {
    let jobs = sessions().try_lock().map_err(|_| "深度解压正在更新，请稍后重试")?;
    let mut active = BTreeMap::new();
    for (id, job) in jobs.iter() {
        let state = job.try_lock().map_err(|_| "深度解压正在运行，请稍后重试")?;
        if let Some(path) = state.engine.recovery_location() {
            active.insert(path.to_owned(), *id);
        }
    }
    Ok(active)
}

pub fn recovery_folders() -> Result<Vec<qzip_core::engine::recovery_files::Folder>, String> {
    let mut folders = qzip_core::engine::recovery_files::list()?;
    let live = active_recovery();
    let busy = live.is_err() || crate::batch_resume::running() || crate::jobs::running();
    for folder in &mut folders {
        folder.busy = busy;
        folder.session = live.as_ref().ok().and_then(|m| m.get(&PathBuf::from(&folder.path))).copied();
        folder.can_recycle &= !folder.busy && folder.session.is_none();
    }
    Ok(folders)
}

pub fn recycle_recovery_folders(selected: Vec<(String, String)>) -> Result<usize, String> {
    use qzip_core::engine::recovery_files;
    let check = || {
        if crate::batch_resume::running() || crate::jobs::running() {
            return Err("当前仍有任务正在运行，请稍后重试".to_string());
        }
        let held = recovery_files::review_selection(&selected)?;
        let live = active_recovery()?;
        if held.paths.iter().any(|path| live.contains_key(&PathBuf::from(path))) {
            return Err("请先结束对应的深度解压会话".to_string());
        }
        Ok(held)
    };
    let held = check()?;
    let paths = crate::desktop::recycle_candidates(held.paths.clone())?;
    if held.paths != paths { return Err("恢复目录路径已变化，请刷新后再试".into()); }
    let count = crate::desktop::perform_recycle(&paths, || {
        let current = check()?;
        if current.paths != paths { return Err("恢复目录清单已变化".into()); }
        drop(current);
        drop(held);
        Ok(())
    })?;
    for path in paths { recovery_files::retire_missing(std::path::Path::new(&path)); }
    Ok(count)
}

// A convenience suggestion, never a reservation. Publication still requires
// a new directory and checks the actual destination under the parent handle.
fn free_recovery_folder(value: &str) -> Option<String> {
    use std::path::{Component, Path, Prefix};
    let path = Path::new(value);
    if !path.is_absolute()
        || !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        || path.components().any(|p| matches!(p, Component::ParentDir))
    {
        return None;
    }
    let leaf = path.file_name()?.to_str()?;
    if leaf.contains(':') || !["-恢复", "-解包", "-取回"].iter().any(|s| leaf.ends_with(s)) {
        return None;
    }
    let parent = path.parent()?;
    crate::desktop::no_links(parent).ok()?;
    for number in 0..=1000 {
        let candidate = if number == 0 {
            path.to_owned()
        } else {
            parent.join(format!("{leaf} ({number})"))
        };
        match std::fs::symlink_metadata(&candidate) {
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return candidate.to_str().map(str::to_owned);
            }
            Err(_) => return None,
        }
    }
    None
}

pub fn suggest_recovery_folder(path: String) -> Option<String> {
    free_recovery_folder(&path)
}

#[cfg(test)]
mod quick_tests {
    use super::*;
    use qzip_core::engine::deep_extract::Settings;
    use std::fs;

    #[test]
    fn quick_recycling_only_hands_verified_roots_to_the_shell_after_publication() {
        let stream = crate::jobs::recycle_formats::zstd();
        let compound = crate::jobs::recycle_formats::tlz();
        for (name, bytes, output, expected) in [
            ("资料.rar", include_bytes!("../../qzip-rs/tests/fixtures/deep/rar5-m3.rar").as_slice(), "bigtext_64k.bin", 65536),
            ("sample.rar", include_bytes!("../../qzip-rs/tests/fixtures/deep/rar15/compressed.rar").as_slice(), "payload.txt", 21),
            ("renamed.data", include_bytes!("../../qzip-rs/tests/fixtures/deep/rar15/compressed.rar").as_slice(), "payload.txt", 21),
            ("raw.zst", stream.as_slice(), "raw", 16),
            ("packed.tlz", compound.as_slice(), "hello.txt", 704),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join(name);
            fs::write(&path, bytes).unwrap();
            let request = Request { inputs: vec![path.display().to_string()], ..Request::default() };
            let guards = acquire_sources(&request).unwrap();
            let settings = Settings {
                dedicated_output: true,
                recovery_directory: Some(temp.path().join("recovery").display().to_string()),
                ..Default::default()
            };
            let mut session = Session::start(request.inputs.clone(), "", true, Default::default(), settings).unwrap();
            assert!(recycle_completed(&session, guards, None, &JobControl::new(),
                |_| panic!("unpublished results")).is_err());
            let guards = acquire_sources(&request).unwrap();
            let result = session.drive(&JobControl::new()).unwrap();
            assert!(result.finished && !result.partial, "{}", result.summary);
            let cancelled = JobControl::new();
            cancelled.cancel();
            assert!(recycle_completed(&session, guards, None, &cancelled,
                |_| panic!("cancelled job")).is_err());
            let guards = acquire_sources(&request).unwrap();
            let control = JobControl::new();
            let receipt = recycle_completed(&session, guards, None, &control, |guard| {
                guard.unchanged()?;
                assert_eq!(control.snapshot().phase, "recycling");
                assert_eq!(fs::metadata(PathBuf::from(&result.outputs[0]).join(output)).unwrap().len(), expected);
                // Exercise the handoff and failure receipt without touching the system bin.
                Err("simulated unavailable recycle bin".into())
            }).unwrap();
            assert!(receipt.recycled.is_empty());
            assert_eq!(receipt.retained, request.inputs);
            let mut proof = serde_json::json!({});
            receipt.append(&mut proof);
            assert!(proof["recycle_error"].as_str().unwrap().contains("simulated"));
            assert!(proof.get("recycle_uncertain").is_none());
            assert_eq!(fs::read(&path).unwrap(), bytes);
            let guards = acquire_sources(&request).unwrap();
            let recovered = temp.path().join("mock-bin");
            let receipt = recycle_completed(
                &session, guards, None, &JobControl::new(), |guard| {
                    guard.unchanged()?;
                    drop(guard);
                    fs::rename(&path, &recovered).map_err(|error| error.to_string())
                }
            ).unwrap();
            assert_eq!(receipt.recycled, request.inputs);
            assert!(receipt.retained.is_empty());
            let mut proof = serde_json::json!({});
            receipt.append(&mut proof);
            assert!(proof.get("recycle_error").is_none());
            assert!(proof.get("recycle_uncertain").is_none());
            assert!(!path.exists());
            assert_eq!(fs::read(recovered).unwrap(), bytes);
            assert_eq!(fs::metadata(PathBuf::from(&result.outputs[0]).join(output)).unwrap().len(), expected);
        }
    }

    #[test]
    fn deep_recycle_refuses_uncertain_groups_and_unreviewed_selections() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first.zst");
        let second = temp.path().join("second.rar");
        let rar = include_bytes!("../../qzip-rs/tests/fixtures/deep/rar5-m3.rar");
        let bytes = crate::jobs::recycle_formats::zstd();
        fs::write(&first, &bytes).unwrap();
        fs::write(&second, rar).unwrap();
        let mut request = Request {
            inputs: vec![first.display().to_string(), second.display().to_string()],
            ..Request::default()
        };
        request.require_selection = true;
        assert!(acquire_sources(&request).is_err());
        request.require_selection = false;
        request.options.selected.push("one.txt".into());
        assert!(acquire_sources(&request).is_err());
        request.options.selected.clear();
        request.options.overwrite = "skip".into();
        assert!(acquire_sources(&request).is_err());
        request.options.overwrite = "error".into();
        let guards = acquire_sources(&request).unwrap();
        let settings = Settings {
            dedicated_output: true,
            recovery_directory: Some(temp.path().join("recovery").display().to_string()),
            ..Default::default()
        };
        let control = JobControl::new();
        let mut session = Session::start(request.inputs.clone(), "", true, Default::default(), settings).unwrap();
        let result = session.drive(&control).unwrap();
        assert!(result.finished && !result.partial, "{}", result.summary);
        // A companion appeared after publication. No verified sibling is
        // submitted when any root can no longer prove its single-volume status.
        fs::write(temp.path().join("second.r00"), b"ordinary fixture").unwrap();
        assert!(recycle_completed(&session, guards, None, &control, |_| {
            panic!("late companion should have stopped the whole group")
        }).is_err());
        assert_ne!(control.snapshot().phase, "recycling");
        assert_eq!(fs::read(first).unwrap(), bytes);
        assert_eq!(fs::read(second).unwrap(), rar);
    }
}

#[cfg(test)]
mod recovery_suggestions {
    use super::free_recovery_folder;

    #[test]
    fn numbered_suggestion_skips_existing_files_and_directories_without_creating_anything() {
        let temp = tempfile::tempdir().unwrap();
        for suffix in ["-恢复", "-取回", "-解包"] {
            let path = temp.path().join(format!("示例{suffix}"));
            let value = path.to_str().unwrap();
            assert_eq!(free_recovery_folder(value).as_deref(), Some(value));
            std::fs::create_dir(&path).unwrap();
            std::fs::write(format!("{value} (1)"), b"keep").unwrap();
            assert_eq!(free_recovery_folder(value), Some(format!("{value} (2)")));
            assert!(!std::path::Path::new(&format!("{value} (2)")).exists());
        }
    }
}
