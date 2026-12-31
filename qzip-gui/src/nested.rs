//! Owns private nested archive workspaces for the lifetime of their tabs.
mod lease;
mod opening;
mod reopen;
mod snapshot;
mod writeback;
pub use writeback::{review_writeback, WritebackReview};
pub use snapshot::{changed_ids, plan_close, summaries, ClosePlan, CloseTab, Summary};
pub use opening::{
    accept_opened, archive_location, claim_reopened, release_after_listing, release_unopened,
    ArchiveLocation,
};
pub use lease::{hold, SessionLease};
pub(crate) use lease::hold_repair;
use qzip_core::{
    engine::{
        nested::{ordinary_recovery_zip, ArchiveRevision, EditReceipt, NestedArchive, WorkingCopyCheck},
        EngineOptions, JobControl,
    },
    operations::{OperationResponse, Request},
};
use serde::Serialize;
use crate::edit_copies::{self, CopyRecord, NestedCopy};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex, OnceLock,
    },
};

struct Session {
    leases: std::sync::Arc<()>,
    unopened: bool,
    archive: NestedArchive,
    // Filesystem spelling, not the TEMP alias used to create the private copy.
    // Cache before editing: atomic replacement must not change graph identity.
    path_key: String,
    // After a local publication, recheck the member before binding the
    // workspace to the next revision of the parent listing.
    parent_review: Option<String>,
    edit_generation: u64,
    parent: String,
    member: String,
    options: EngineOptions,
    dirty: bool,
    conflict: bool,
    writeback_block: Option<String>,
    editor: Option<crate::editor_process::EditorProcess>,
    recovery: Recovery,
    recovery_unavailable: bool,
}
enum Recovery {
    Unchecked,
    Disabled,
    Armed(NestedCopy),
}
impl Session {
    fn held(&self) -> bool {
        std::sync::Arc::strong_count(&self.leases) > 1
    }
    fn recovered_path(&self) -> Option<&str> {
        matches!(self.recovery, Recovery::Armed(_)).then(|| self.archive.path().to_str()).flatten()
    }
    fn register_recovery(&self, copy: NestedCopy) -> Result<(), String> {
        edit_copies::remember(CopyRecord {
            path: self.archive.path().to_string_lossy().into_owned(),
            parent: self.parent.clone(),
            member: self.member.clone(),
            nested: Some(copy),
        })
    }
    fn clear_recovery(&mut self) -> Result<(), String> {
        if let Some(path) = self.recovered_path() {
            edit_copies::forget(path)?;
            self.recovery = Recovery::Unchecked;
        }
        Ok(())
    }
    fn publish_recovery(&mut self, revision: &ArchiveRevision) -> Result<bool, String> {
        if self.recovery_unavailable {
            return Err("无法绑定临时工作副本".into());
        }
        if let Recovery::Armed(copy) = &self.recovery {
            let mut copy = copy.clone();
            if !copy.proof.record_commit(self.archive.path(), revision)? {
                return Ok(false);
            }
            self.register_recovery(copy.clone())?;
            self.recovery = Recovery::Armed(copy);
        }
        Ok(true)
    }
}
#[derive(Clone, Serialize)]
pub struct View {
    pub id: u64,
    pub path: String,
    pub parent: String,
    pub member: String,
    pub dirty: bool,
    pub conflict: bool,
    pub external: bool,
    pub held: bool,
}
static SESSIONS: OnceLock<Mutex<BTreeMap<u64, Session>>> = OnceLock::new();
// Exclude new registrations while any recycle is committing. Session
// queries and long-running archive preparation do not take this gate.
static RECYCLE_ADMISSION: Mutex<()> = Mutex::new(());
static NEXT: AtomicU64 = AtomicU64::new(1);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static DIRTY: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn has_sessions()->bool {
    ACTIVE.load(Ordering::SeqCst)
}
#[cfg(test)]
thread_local! {
    static TEST_SAVE_REVISION: std::cell::RefCell<Option<ArchiveRevision>> = const { std::cell::RefCell::new(None) };
}
fn registry() -> &'static Mutex<BTreeMap<u64, Session>> {
    SESSIONS.get_or_init(Default::default)
}
fn key(path: &str) -> String {
    path.replace('/', "\\")
        .trim_start_matches("\\\\?\\")
        .to_owned()
}
fn request_key(path: &str) -> String {
    key(&crate::instance::canonical_archive_path(path.to_owned())
        .unwrap_or_else(|_| path.to_owned()))
}
fn view(id: u64, s: &Session) -> View {
    View {
        id,
        path: s.archive.path().to_string_lossy().into_owned(),
        parent: s.parent.clone(),
        member: s.member.clone(),
        dirty: s.dirty,
        conflict: s.conflict,
        external: s.editor.is_some(),
        held: s.held(),
    }
}
fn update_dirty(sessions: &BTreeMap<u64, Session>) {
    ACTIVE.store(!sessions.is_empty(), Ordering::SeqCst);
    DIRTY.store(
        sessions.values().any(|s| s.dirty || s.editor.is_some()),
        Ordering::SeqCst,
    );
}
pub fn dirty() -> bool {
    DIRTY.load(Ordering::SeqCst)
}
pub fn cleanup_if_idle() -> Option<bool> {
    // Dropping workspaces can touch disk. Only the registry decision and
    // detachment need to happen under the job-admission lock.
    let removed = crate::jobs::if_idle(take_clean_sessions)?;
    if let Some(sessions) = &removed {
        let paths = sessions.values().filter_map(Session::recovered_path).collect::<Vec<_>>();
        let _ = crate::edit_copies::forget_many(&paths);
    }
    Some(removed.is_some())
}
fn take_clean_sessions() -> Option<BTreeMap<u64, Session>> {
    if dirty() {
        return None;
    }
    let mut sessions = registry().lock().ok()?;
    if sessions.values().any(|session| session.dirty || session.editor.is_some() || session.held()) {
        return None;
    }
    GENERATION.fetch_add(1, Ordering::Relaxed);
    ACTIVE.store(false, Ordering::SeqCst);
    DIRTY.store(false, Ordering::SeqCst);
    Some(std::mem::take(&mut *sessions))
}
#[cfg(test)]
fn cleanup() {
    let mut sessions = registry().lock().unwrap_or_else(|e| e.into_inner());
    GENERATION.fetch_add(1, Ordering::Relaxed);
    sessions.clear();
    ACTIVE.store(false, Ordering::SeqCst);
    DIRTY.store(false, Ordering::SeqCst);
}

pub fn open_job(
    parent: String,
    member: String,
    options: EngineOptions,
) -> Result<OperationResponse, String> {
    open_impl(parent, member, options, None)
}
pub fn edit_job(
    parent: String,
    member: String,
    options: EngineOptions,
    editor: String,
) -> Result<OperationResponse, String> {
    open_impl(parent, member, options, Some(editor))
}
fn open_impl(
    parent: String,
    member: String,
    mut options: EngineOptions,
    editor: Option<String>,
) -> Result<OperationResponse, String> {
    let parent = crate::instance::canonical_archive_path(parent)?;
    // The opening credential only authorizes this read. NestedArchive owns
    // its own parent identity and edit receipts for later session saves.
    let expected = options.reviewed_archive.take();
    let reviewed = reopen::review(&parent, expected.as_deref(), &options)?;
    options.selected.clear();
    options.edit_receipt = None;
    const MAX_OPEN_WORKSPACES: usize = 256;
    let editing = editor.is_some();
    let member_key = key(&member).to_lowercase();
    let existing = |sessions: &mut BTreeMap<u64, Session>, fresh: Option<&NestedArchive>|
        -> Result<Option<OperationResponse>, String> {
        if let Some((&id, session)) = sessions.iter_mut().find(|(_, session)| {
            key(&session.parent) == key(&parent) && key(&session.member).to_lowercase() == member_key
        }) {
            if editing || session.editor.is_some() {
                return Err("该成员已在另一会话中打开，请先完成并关闭它".into());
            }
            if !reopen::matches(session, &member, &options, reviewed.revision(), fresh)? {
                return Ok(None);
            }
            session.unopened = false;
            return opening::receipt(id, session, false).map(Some);
        }
        if sessions.len() >= MAX_OPEN_WORKSPACES {
            return Err("打开的内层归档和编辑工作区过多，请关闭暂不用的会话".into());
        }
        Ok(None)
    };
    let generation = {
        let mut sessions = registry().lock().map_err(|_| "内层归档会话不可用")?;
        if let Some(response) = existing(&mut sessions, None)? {
            return Ok(response);
        }
        GENERATION.load(Ordering::Relaxed)
    };
    // Extract outside the shared registry lock. The engine pins the outer
    // archive during extraction, and each work copy owns a private directory.
    let archive = if editor.is_some() {
        NestedArchive::open_external(&parent, &member, &options, &crate::edit_copies::root()?)?
    } else {
        NestedArchive::open_with_recovery(&parent, &member, &options)?
    };
    let path_key = key(&crate::desktop::canonical_spelling(archive.path(), false)?);
    let _admission = RECYCLE_ADMISSION.lock().map_err(|_| "会话登记暂不可用")?;
    let mut sessions = registry().lock().map_err(|_| "内层归档会话不可用")?;
    if GENERATION.load(Ordering::Relaxed) != generation {
        return Err("内层归档会话已关闭".into());
    }
    if let Some(response) = existing(&mut sessions, Some(&archive))? {
        return Ok(response);
    }
    archive.check_parent_current()?;

    let process = match editor {
        Some(editor) => {
            if options
                .control
                .as_ref()
                .is_some_and(|c| c.cancelled.load(Ordering::SeqCst))
            {
                return Err("operation cancelled".into());
            }
            crate::edit_copies::remember(crate::edit_copies::CopyRecord {
                path: archive.path().to_string_lossy().into_owned(),
                parent: opening::display_parent(&sessions, &parent),
                member: member.clone(),
                nested: None,
            })?;
            let process =
                match crate::editor_process::EditorProcess::launch(&editor, archive.path()) {
                    Ok(process) => process,
                    Err(error) => {
                        let _ = crate::edit_copies::forget(&archive.path().to_string_lossy());
                        return Err(error);
                    }
                };
            archive.retain_working_copy(true);
            Some(process)
        }
        None => None,
    };
    options.control = None;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let recovery = if process.is_none() && options.password.is_none() {
        Recovery::Unchecked
    } else {
        Recovery::Disabled
    };
    let session = Session {
        leases: Default::default(),
        unopened: !editing,
        archive,
        path_key,
        parent_review: Some(reviewed.revision().to_owned()),
        edit_generation: 0,
        parent,
        member,
        options,
        dirty: false,
        conflict: false,
        writeback_block: None,
        editor: process,
        recovery,
        recovery_unavailable: false,
    };
    let result = opening::receipt(id, &session, true)?;
    sessions.insert(id, session);
    update_dirty(&sessions);
    Ok(result)
}
fn session_views() -> Vec<View> {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(&id, s)| view(id, s))
        .collect()
}
pub(crate) fn active_copy_paths() -> HashSet<String> {
    registry().lock().unwrap_or_else(|e| e.into_inner()).values()
        .map(|session| session.archive.path().to_string_lossy().into_owned()).collect()
}
pub fn nested_sessions() -> Result<Vec<View>, String> {
    Ok(session_views())
}
pub fn close_nested(ids: Vec<u64>, discard: bool) -> Result<(), String> {
    crate::verification::revoke();
    close_sessions(ids, discard)
}
fn close_sessions(ids: Vec<u64>, discard: bool) -> Result<(), String> {
    crate::jobs::if_idle(|| close_idle_sessions(ids, discard))
        .unwrap_or_else(|| Err("请等待当前任务完成".into()))?;
    Ok(())
}
fn close_idle_sessions(ids: Vec<u64>, discard: bool) -> Result<Vec<Session>, String> {
    let mut sessions = registry().lock().map_err(|_| "内层归档会话不可用")?;
    if ids.iter().filter_map(|id| sessions.get(id)).any(Session::held) {
        return Err("文件管理窗口仍在使用此内层压缩包。请先关闭相关窗口再试。".into());
    }
    let paths = ids
        .iter()
        .filter_map(|id| sessions.get(id))
        .map(|s| s.path_key.clone())
        .collect::<Vec<_>>();
    if sessions
        .iter()
        .any(|(id, s)| !ids.contains(id) && paths.contains(&key(&s.parent)))
    {
        return Err("请先关闭更深一层的压缩包标签".into());
    }
    if !discard
        && ids
            .iter()
            .filter_map(|id| sessions.get(id))
            .any(|s| s.dirty)
    {
        return Err("内层压缩包尚未写回，请保存或明确放弃更改".into());
    }
    if ids
        .iter()
        .any(|id| sessions.get(id).is_some_and(|s| s.editor.is_some()))
    {
        return Err("请通过外部编辑会话确认写回或结束编辑".into());
    }
    let records = ids.iter().filter_map(|id| sessions.get(id).and_then(Session::recovered_path)).collect::<Vec<_>>();
    // Removing the owned workspace also invalidates any stale index entry.
    // An unavailable index must not veto an explicit discard or clean close.
    let _ = edit_copies::forget_many(&records);
    let removed = ids.into_iter().filter_map(|id| sessions.remove(&id)).collect();
    update_dirty(&sessions);
    Ok(removed)
}
pub fn validate_request(request: &Request, recycle: bool) -> Result<(), String> {
    if !recycle {
        return Ok(());
    }
    let path = request_key(&request.path);
    if recycle
        && registry()
            .lock()
            .map_err(|_| "内层归档会话不可用")?
            .values()
            .any(|s| s.path_key == path || key(&s.parent) == path)
    {
        return Err("请先保存并关闭内层标签，再回收压缩包".into());
    }
    Ok(())
}

pub(crate) fn manual_recycle<T>(
    paths: Vec<String>, perform: impl FnOnce(&[String]) -> Result<T, String>,
) -> Result<T, String> {
    let paths = crate::desktop::recycle_candidates(paths)?;
    let _admission = recycle_admission(paths.iter().map(std::path::Path::new))?;
    perform(&paths)
}

/// Hold this gate from the last session check until the receiver returns.
/// An editor can open during extraction. Its registration must either be
/// visible here or revalidate its parent after this operation finishes.
pub(crate) fn recycle_admission<'a>(
    paths: impl IntoIterator<Item = &'a std::path::Path>,
) -> Result<std::sync::MutexGuard<'static, ()>, String> {
    let admission = RECYCLE_ADMISSION.lock().map_err(|_| "会话登记暂不可用")?;
    let sessions = registry().lock().map_err(|_| "内层归档会话不可用")?;
    for target in paths {
        check_active_target(&sessions, target)?;
    }
    Ok(admission)
}

/// Advisory only. Never wait on a long-running edit from the UI thread.
/// The worker checks canonical paths again while holding RECYCLE_ADMISSION.
pub fn check_recycle_available(path: &std::path::Path) -> Result<(), String> {
    if !has_sessions() {
        return Ok(());
    }
    let sessions = registry().try_lock().map_err(|_| "编辑会话正在更新，请稍后重试。")?;
    check_active_target(&sessions, path)
}

fn check_active_target(
    sessions: &BTreeMap<u64, Session>,
    target: &std::path::Path,
) -> Result<(), String> {
    if sessions.values().any(|s| conflicts_with_recycle(target, &s.parent, &s.path_key)) {
        return Err("请先完成外部编辑或保存并关闭内层标签，再将压缩包移到回收站。".into());
    }
    Ok(())
}

fn conflicts_with_recycle(target: &std::path::Path, parent: &str, working: &str) -> bool {
    std::path::Path::new(parent).starts_with(target)
        || std::path::Path::new(working).starts_with(target)
}

#[cfg(test)]
mod recycle_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn open_editor_blocks_parent_and_workspace_but_not_similarly_named_files() {
        let active = |target: &str| {
            conflicts_with_recycle(Path::new(target), r"C:\docs\a.zip", r"C:\work\notes.txt")
        };
        assert!(active(r"C:\docs\a.zip"));
        assert!(active(r"C:\work\notes.txt"));
        assert!(active(r"C:\docs"));
        assert!(active(r"C:\work"));
        assert!(!active(r"C:\docs\a"));
        assert!(!active(r"C:\docs\a.zip.bak"));
        assert!(!active(r"C:\work\notes"));
    }

    #[test]
    fn registration_is_excluded_while_receiver_is_active() {
        let _registry = crate::jobs::test_registry_guard();
        let _gate = recycle_admission([Path::new(r"C:\fixture\sealed.zip")]).unwrap();
        assert!(matches!(
            RECYCLE_ADMISSION.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        ));
    }
}
fn acknowledge(
    sessions: &mut BTreeMap<u64, Session>,
    path: &str,
    revision: &ArchiveRevision,
    skip: Option<u64>,
) -> Result<Option<String>, String> {
    let mut warning = None;
    let mut mismatched = None;
    for (&id, session) in sessions.iter_mut() {
        if skip == Some(id) {
            continue;
        }
        if session.path_key == key(path) {
            session.dirty = true;
            session.edit_generation = session.edit_generation.wrapping_add(1);
            match session.publish_recovery(revision) {
                Ok(true) => {}
                Ok(false) => {
                    mismatched = Some(id);
                    break;
                }
                Err(error) => {
                    warning = Some(format!("内层更改已保存在当前标签，跨会话恢复登记未完成。关闭前请保存或另存为：{error}"));
                }
            }
        }
        if key(&session.parent) == key(path) {
            match session
                .archive
                .rebind_after_commit(revision, &session.options)
            {
                Ok(true) => {
                    session.parent_review = None;
                    session.conflict = session.writeback_block.is_some();
                }
                _ => session.conflict = true,
            }
        }
    }
    let outcome = if let Some(id) = mismatched {
        let context = "当前工作副本与本次写入的文件不一致，跨会话恢复登记未更新。";
        let message = if let Some(child) = skip.and_then(|child| sessions.get_mut(&child)) {
            // This is still the last confirmed copy. Closing it must require
            // the user's explicit decision even though the first write ran.
            child.dirty = true;
            child.conflict = true;
            format!("{context}已停止向外写回，请从「{}」标签另存为。", child.member)
        } else {
            format!("{context}此标签无法写回外层，请检查副本后另存为。")
        };
        let session = sessions.get_mut(&id).unwrap();
        session.conflict = true;
        session.writeback_block = Some(message.clone());
        Err(message)
    } else {
        Ok(warning)
    };
    update_dirty(sessions);
    outcome
}
pub fn committed(path: &str, revision: &ArchiveRevision) -> Option<String> {
    let path = request_key(path);
    let mut sessions = registry().lock().unwrap_or_else(|e| e.into_inner());
    acknowledge(&mut sessions, &path, revision, None).unwrap_or_else(Some)
}
pub fn save_job(path: &str, control: &JobControl) -> Result<OperationResponse, String> {
    save_recording(path, control, false, None, &mut Vec::new())
}

/// Collect only actual commit receipts, including parents written before a
/// later conflict or cancellation. The caller owns this collection per job.
pub(crate) fn save_recording(
    path: &str,
    control: &JobControl,
    external: bool,
    review: Option<&WritebackReview>,
    writes: &mut Vec<String>,
) -> Result<OperationResponse, String> {
    if external && !external_changed(path, control)? {
        return Ok(OperationResponse::Json(serde_json::json!({
            "saved":false, "unchanged":true, "written_parents":[]
        })));
    }
    save_impl(path, control, external, review, writes)
}

fn save_impl(
    path: &str,
    control: &JobControl,
    external_confirmed: bool,
    review: Option<&WritebackReview>,
    writes: &mut Vec<String>,
) -> Result<OperationResponse, String> {
    let path = request_key(path);
    let mut sessions = registry().lock().map_err(|_| "内层归档会话不可用")?;
    let id = sessions
        .iter()
        .find_map(|(&id, s)| (s.path_key == path).then_some(id))
        .ok_or("内层归档会话已关闭")?;
    let pending = writeback::order(&sessions, id)?;
    if let Some(review) = review {
        review.check(id, &sessions, &pending)?;
    }
    if let Some(message) = pending.iter().find_map(|id| sessions[id].writeback_block.as_ref()) {
        return Err(message.clone());
    }
    if (sessions[&id].editor.is_some() && !external_confirmed)
        || pending
            .iter()
            .any(|other| *other != id && sessions[other].editor.is_some())
    {
        return Err("请通过外部编辑会话确认写回包内文件".into());
    }
    let mut warning = None;
    for id in pending {
        let session = sessions.get(&id).ok_or("内层归档会话已关闭")?;
        if !session.dirty {
            continue;
        }
        if control.cancelled.load(Ordering::SeqCst) {
            return Err("operation cancelled".into());
        }
        let sensitive = matches!(session.recovery, Recovery::Disabled);
        let parent = key(&session.parent);
        if let Some((&parent_id, _)) = sessions.iter().find(|(_, s)| s.path_key == parent) {
            arm_recovery(&mut sessions, parent_id, sensitive)?;
        }
        let (parent, receipt) = {
            let session = sessions.get_mut(&id).ok_or("内层归档会话已关闭")?;
            let mut options = session.options.clone();
            options.control = Some(control.clone());
            let receipt = EditReceipt::capture(&mut options);
            if let Err(error) = session.archive.save(&options) {
                let reason = match error.as_str() {
                    "expected exactly one nested archive member" |
                    "parent archive or its member changed since opening" => {
                        session.conflict = true;
                        "父包或包内条目已变化，未覆盖该层。请先另存工作副本。".to_owned()
                    }
                    "nested archive write-back verification failed" =>
                        "写回校验失败，工作副本已保留。请另存后检查内容。".to_owned(),
                    "operation cancelled" => "已取消写回，工作副本已保留。".to_owned(),
                    _ => format!("写回失败，工作副本已保留。{error}"),
                };
                return Err(format!("「{}」{reason}", session.member));
            }
            session.dirty = false;
            session.conflict = false;
            session.parent_review = None;
            (session.parent.clone(), receipt.take())
        };
        #[cfg(test)]
        let receipt = receipt.map(|actual| {
            TEST_SAVE_REVISION.with(|revision| revision.borrow_mut().take().unwrap_or(actual))
        });
        update_dirty(&sessions);
        if let Some(receipt) = receipt {
            writes.push(parent.clone());
            if let Some(message) = acknowledge(&mut sessions, &parent, &receipt, Some(id))? {
                warning = Some(message);
                // The earlier child is still useful if the new parent could
                // not be registered and saving the outer archive later fails.
                continue;
            }
        }
        if let Err(error) = sessions.get_mut(&id).ok_or("内层归档会话已关闭")?.clear_recovery() {
            warning = Some(format!("内层更改已写回，但恢复登记未能清除：{error}"));
        }
    }
    Ok(OperationResponse::Json(serde_json::json!({"saved":true,"recovery_warning":warning,"written_parents":writes})))
}

fn plain_recovery_chain(sessions: &BTreeMap<u64, Session>, id: u64) -> Option<(String, Vec<String>)> {
    let mut session = &sessions[&id];
    if !ordinary_recovery_zip(session.archive.path()) {
        return None;
    }
    let mut members = Vec::new();
    for _ in 0..sessions.len() {
        if matches!(session.recovery, Recovery::Disabled)
            || !session.archive.has_ordinary_source()
        {
            return None;
        }
        members.push(session.member.clone());
        let parent = key(&session.parent);
        match sessions.values().find(|candidate| candidate.path_key == parent) {
            Some(ancestor) => session = ancestor,
            None => {
                members.reverse();
                return Some((session.parent.clone(), members));
            }
        }
    }
    None
}

fn arm_recovery(sessions: &mut BTreeMap<u64, Session>, id: u64, sensitive: bool) -> Result<(), String> {
    let state = &sessions[&id].recovery;
    if matches!(state, Recovery::Disabled) {
        return Ok(());
    }
    let origin = (!sensitive && matches!(state, Recovery::Unchecked))
        .then(|| plain_recovery_chain(sessions, id)).flatten();
    let session = sessions.get_mut(&id).ok_or("内层归档会话已关闭")?;
    if sensitive {
        if matches!(&session.recovery, Recovery::Armed(copy) if copy.proof.has_commit()) {
            session.clear_recovery().map_err(|error| format!("无法在处理密码数据前撤销旧恢复登记：{error}"))?;
        }
        session.recovery = Recovery::Disabled;
        session.recovery_unavailable = false;
    } else if matches!(session.recovery, Recovery::Unchecked) {
        if let Some((outer, members)) = origin {
            match session.archive.recovery_copy() {
                Ok(proof) => {
                    // Only a confirmed edit can be recovered after a restart.
                    session.recovery = Recovery::Armed(NestedCopy { outer, members, proof });
                    session.recovery_unavailable = false;
                }
                Err(_) => session.recovery_unavailable = true,
            }
        } else {
            session.recovery = Recovery::Disabled;
            session.recovery_unavailable = false;
        }
    }
    Ok(())
}

pub fn track(request: &mut Request) -> Result<Option<EditReceipt>, String> {
    if !matches!(
        request.operation.as_str(),
        "add" | "archive-add" | "archive-move" | "archive-copy" | "delete" | "rename" | "comment-set"
    ) {
        return Ok(None);
    }
    let mut sessions = registry().lock().map_err(|_| "内层归档会话不可用")?;
    if sessions.is_empty() {
        return Ok(None);
    }
    let path = request_key(&request.path);
    if let Some((&id, _)) = sessions.iter().find(|(_, session)| session.path_key == path) {
        // Projection from an archive can contain data decoded using another
        // password context, even if the destination itself has no password.
        let sensitive = request.options.password.is_some() || request.source_archive.is_some();
        arm_recovery(&mut sessions, id, sensitive)?;
    }
    if sessions
        .values()
        .any(|s| key(&s.parent) == path || s.path_key == path)
    {
        Ok(Some(EditReceipt::capture(&mut request.options)))
    } else {
        Ok(None)
    }
}

#[derive(Serialize)]
pub struct ExternalView {
    pub id: u64,
    pub path: String,
    pub parent: String,
    pub member: String,
    pub state: String,
    pub launcher_exited: bool,
}
pub fn external_edits() -> Result<Vec<ExternalView>, String> {
    let sessions = registry().lock().map_err(|_| "编辑会话不可用")?;
    Ok(sessions
        .iter()
        .filter_map(|(&id, s)| {
            s.editor.as_ref().map(|editor| {
                let state = editor.state().unwrap_or("handoff").to_owned();
                ExternalView {
                    launcher_exited: editor.launcher_exited(),
                    id,
                    path: s.archive.path().to_string_lossy().into_owned(),
                    parent: s.parent.clone(),
                    member: s.member.clone(),
                    state,
                }
            })
        })
        .collect())
}
fn external_check(id: u64) -> Result<WorkingCopyCheck, String> {
    let sessions = registry().lock().map_err(|_| "编辑会话不可用")?;
    let session = sessions.get(&id).filter(|s| s.editor.is_some()).ok_or("编辑会话已结束")?;
    Ok(session.archive.working_copy_check())
}
pub fn inspect_external_edit(id: u64) -> Result<bool, String> {
    external_check(id)?.changed(&JobControl::new())
}
pub fn external_save_job(path: &str, control: &JobControl) -> Result<OperationResponse, String> {
    save_recording(path, control, true, None, &mut Vec::new())
}
fn external_changed(path: &str, control: &JobControl) -> Result<bool, String> {
    let path_key = request_key(path);
    let (id, check) = {
        let sessions = registry().lock().map_err(|_| "编辑会话不可用")?;
        let (&id, s) = sessions.iter().find(|(_, s)| s.path_key == path_key && s.editor.is_some())
            .ok_or("编辑会话已结束")?;
        (id, s.archive.working_copy_check())
    };
    let changed = check.changed(control)?;
    {
        let mut sessions = registry().lock().map_err(|_| "编辑会话不可用")?;
        let session = sessions.get_mut(&id).ok_or("编辑会话已结束")?;
        if session.archive.working_copy_check() != check { return Err("编辑会话已变化，请重新检查".into()); }
        // The explicit save command is the only operation that authorizes these bytes.
        // save() pins the working file again for the complete transactional write-back.
        session.dirty = changed;
    }
    Ok(changed)
}
pub fn finish_external_edit(id: u64, discard: bool) -> Result<Option<String>, String> {
    crate::verification::revoke();
    if crate::jobs::running() {
        return Err("请等待当前任务完成".into());
    }
    if discard { return release_external_edit(id, None); }
    let check = external_check(id)?;
    check.while_checked(&JobControl::new(), |changed| {
        if changed {
            return Err("文件仍有未写回的更改，请重新确认或选择不写回".into());
        }
        release_external_edit(id, Some(&check))
    })
}
fn release_external_edit(id: u64, check: Option<&WorkingCopyCheck>) -> Result<Option<String>, String> {
    let mut sessions = registry().lock().map_err(|_| "编辑会话不可用")?;
    let session = sessions.get(&id).ok_or("编辑会话已结束")?;
    if session.editor.is_none() {
        return Err("不是外部编辑会话".into());
    }
    if check.is_some_and(|check| check != &session.archive.working_copy_check()) {
        return Err("编辑会话已变化，请重新检查".into());
    }
    // Even a terminated launcher can have handed this document to an
    // already-running host outside our job. Never delete external copies
    // on the strength of process timing or executable name.
    session.archive.retain_working_copy(true);
    let retained = Some(session.archive.path().to_string_lossy().into_owned());
    sessions.remove(&id);
    update_dirty(&sessions);
    Ok(retained)
}

#[cfg(test)]
mod tests;
