//! Ownership of an inner archive between extraction and its first listing.
use super::{registry, update_dirty, view, JobControl, OperationResponse, Session};
use std::path::Path;

pub(super) fn receipt(
    id: u64,
    session: &Session,
    created: bool,
) -> Result<OperationResponse, String> {
    let mut value = serde_json::to_value(view(id, session)).map_err(|e| e.to_string())?;
    value["created"] = created.into();
    Ok(OperationResponse::Json(value))
}

/// Called on a listing completion. This never blocks the GPUI thread. The UI
/// also drops its creation token at this point and never requests a release.
pub fn accept_opened(id: u64) {
    if let Ok(mut sessions) = registry().try_lock() {
        if let Some(session) = sessions.get_mut(&id) {
            session.unopened = false;
        }
    }
}

fn is_provisional(session: &Session, path: &Path) -> bool {
    session.unopened
        && !session.dirty
        && !session.conflict
        && !session.held()
        && session.editor.is_none()
        && session.archive.path() == path
}

/// Explicit adoption through the sessions panel precedes dispatch. Waiting
/// for the UI listing result would leave a gap after Job::finish.
pub fn claim_reopened(id: u64, path: &str) -> Result<(), String> {
    let mut sessions = registry()
        .try_lock()
        .map_err(|_| "正在更新内层压缩包，请稍后重试。")?;
    let session = sessions
        .get_mut(&id)
        .filter(|s| s.editor.is_none() && s.archive.path() == Path::new(path))
        .ok_or("内层压缩包会话已结束，请从原包重新打开。")?;
    session.unopened = false;
    Ok(())
}

pub async fn release_after_listing(id: u64, path: &str) -> Result<bool, String> {
    loop {
        // The attempt itself can race a new admission while hashing. Wait
        // for an event, then re-check the exact session and bytes. No file,
        // job lock or worker thread is held over this await.
        crate::jobs::wait_idle().await?;
        if let Some(released) = try_release_unopened(id, path)? {
            return Ok(released);
        }
    }
}

/// Keep the synchronous API's existing busy result for other callers.
pub fn release_unopened(id: u64, path: &str) -> Result<bool, String> {
    try_release_unopened(id, path)?
        .ok_or_else(|| "仍有任务运行，工作副本已保留在“编辑中的文件”。".into())
}

// None means a competing job won admission. Some(false) means the
// provisional ownership ended and this request may never retry.
/// Only a provisional workspace belonging to this exact failed open may be
/// deleted. An intervening reuse, edit, dependent job or window wins.
fn try_release_unopened(id: u64, path: &str) -> Result<Option<bool>, String> {
    let path = Path::new(path);
    let check = {
        let sessions = registry().lock().map_err(|_| "内层压缩包会话不可用。")?;
        let Some(session) = sessions.get(&id).filter(|s| is_provisional(s, path)) else {
            return Ok(Some(false));
        };
        session.archive.working_copy_check()
    };
    let removed = check.while_checked(&JobControl::new(), |changed| {
        crate::jobs::if_idle(|| {
            let mut sessions = registry().lock().map_err(|_| "内层压缩包会话不可用。")?;
            let Some(session) = sessions.get(&id).filter(|s| is_provisional(s, path)) else {
                return Ok(None);
            };
            if session.archive.working_copy_check() != check
                || sessions
                    .values()
                    .any(|s| super::key(&s.parent) == session.path_key)
            {
                return Ok(None);
            }
            if changed {
                let session = sessions.get_mut(&id).unwrap();
                session.unopened = false;
                session.dirty = true;
                session.conflict = true;
                session.writeback_block =
                    Some("内层副本在首次读取完成前已改变，请先另存并核对内容。".into());
                update_dirty(&sessions);
                return Err("内层工作副本已改变，已保留在“编辑中的文件”。".into());
            }
            let removed = sessions.remove(&id);
            update_dirty(&sessions);
            Ok(removed)
        })
        .transpose()
    })?;
    // Drop the private workspace only after its verification handle and both
    // registry locks have gone out of scope.
    Ok(removed.map(|detached| detached.is_some()))
}

/// A display label must never be parsed as a path or used to authorize a
/// write. The outer path is kept separately, even when it contains " › ".
#[derive(Debug, PartialEq, Eq)]
pub struct ArchiveLocation {
    pub outer: String,
    pub display: String,
}

fn source_trail<'a>(
    mut parent: &'a str,
    limit: usize,
    mut find: impl FnMut(&str) -> Option<(&'a str, &'a str)>,
) -> Result<ArchiveLocation, String> {
    let mut trail = Vec::new();
    while let Some((next, member)) = find(&super::key(parent)) {
        if trail.len() >= limit {
            return Err("内层压缩包的来源关系异常，请重新打开原包。".into());
        }
        trail.push(member);
        parent = next;
    }
    trail.push(parent);
    trail.reverse();
    Ok(ArchiveLocation {
        outer: parent.to_owned(),
        display: trail.join(" › "),
    })
}

fn location(
    sessions: &std::collections::BTreeMap<u64, Session>,
    parent: &str,
) -> Result<ArchiveLocation, String> {
    source_trail(parent, sessions.len(), |key| {
        sessions
            .values()
            .find(|s| s.path_key == key)
            .map(|s| (s.parent.as_str(), s.member.as_str()))
    })
}

/// Resolve only on demand, without waiting for a save or touching the file
/// system. Never fall back to a private working path on a stale tab.
pub fn archive_location(id: u64, path: &str) -> Result<ArchiveLocation, String> {
    let sessions = registry()
        .try_lock()
        .map_err(|_| "正在更新内层压缩包，请稍后重试。")?;
    let session = sessions
        .get(&id)
        .filter(|s| s.editor.is_none() && s.archive.path() == Path::new(path))
        .ok_or("内层标签已变化，请重新打开原包。")?;
    let mut result = location(&sessions, &session.parent)?;
    result.display.push_str(" › ");
    result.display.push_str(&session.member);
    Ok(result)
}

/// Persist a human-readable source trail, not the path of an intermediate
/// private copy that will disappear on normal shutdown.
pub(super) fn display_parent(
    sessions: &std::collections::BTreeMap<u64, Session>,
    parent: &str,
) -> String {
    location(sessions, parent)
        .map(|location| location.display)
        .unwrap_or_else(|_| "来源层级不可用".into())
}

#[cfg(test)]
mod tests {
    use super::source_trail;

    #[test]
    fn outer_path_is_independent_of_punctuation_in_member_names() {
        let outer = r"C:\示例 › 备份\原件.zip";
        let resolved = source_trail("second", 2, |key| match key {
            "second" => Some(("first", "b/影像 › 2.rar")),
            "first" => Some((outer, "a/相册.7z")),
            _ => None,
        })
        .unwrap();
        assert_eq!(resolved.outer, outer);
        assert_eq!(
            resolved.display,
            format!("{outer} › a/相册.7z › b/影像 › 2.rar")
        );
        let root = source_trail(outer, 0, |_| None).unwrap();
        assert_eq!((root.outer.as_str(), root.display.as_str()), (outer, outer));
    }

    #[test]
    fn a_cycle_cannot_expose_a_private_workspace_path() {
        let err = source_trail("private", 1, |_| Some(("private", "member"))).unwrap_err();
        assert!(!err.contains("private"));
    }
}
