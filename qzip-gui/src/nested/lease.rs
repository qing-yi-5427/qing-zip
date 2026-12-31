//! A files window may outlive the tab that supplied its current archive.
//! Never wait on an in-progress save from the UI thread.
use super::{has_sessions, key, registry, Request};
use std::path::Path;
use std::sync::{Arc, TryLockError};

#[derive(Clone, Debug)]
pub struct SessionLease {
    _held: Arc<()>,
}

pub fn hold(id: u64) -> Result<SessionLease, String> {
    let sessions = registry().try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => "正在更新内层压缩包，请稍后重试。",
        TryLockError::Poisoned(_) => "内层压缩包会话不可用。",
    })?;
    let session = sessions.get(&id).ok_or("内层压缩包会话已结束。")?;
    if session.editor.is_some() {
        return Err("外部文档不能作为内层压缩包打开。".into());
    }
    Ok(SessionLease {
        _held: Arc::clone(&session.leases),
    })
}

// NestedArchive joins this exact validated member to a directory it owns.
// Use the filesystem spelling already recorded at open time. A spelling
// alias of TEMP must not hide the directory from the containment check.
fn workspace<'a>(file: &'a str, member: &str) -> Result<&'a Path, String> {
    let depth = qzip_core::engine::validate_name(member)?
        .components()
        .count();
    Path::new(file)
        .ancestors()
        .nth(depth)
        .filter(|root| depth > 0 && root.file_name().is_some())
        .ok_or_else(|| "无法确认工作副本所在的目录。".into())
}

/// Called on the worker. Keep a live member until the repair service has
/// finished checking and publishing. ReviewedInput still pins the exact
/// bytes. No repaired file belongs in a directory cleaned up with a tab.
pub(crate) fn hold_repair(request: &Request) -> Result<Option<SessionLease>, String> {
    if request.operation != "repair" || !has_sessions() {
        return Ok(None);
    }
    let path = key(&crate::desktop::canonical_spelling(
        Path::new(&request.path),
        false,
    )?);
    let dest = std::path::absolute(&request.dest).map_err(|e| e.to_string())?;
    let parent = dest.parent().ok_or("请选择修复结果的保存目录。")?;
    let folder = key(&crate::desktop::canonical_spelling(parent, true)?);
    let sessions = registry().lock().map_err(|_| "内层压缩包会话不可用。")?;
    let mut reader = None;
    for session in sessions.values() {
        if Path::new(&folder).starts_with(workspace(&session.path_key, &session.member)?) {
            return Err("请选择工作副本目录以外的保存位置。".into());
        }
        if session.path_key == path {
            if session.editor.is_some()
                || request
                    .options
                    .reviewed_archive
                    .as_ref()
                    .is_none_or(String::is_empty)
            {
                return Err("请从内层压缩包标签重新选择修复。".into());
            }
            reader = Some(SessionLease {
                _held: Arc::clone(&session.leases),
            });
        }
    }
    Ok(reader)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repair_rejects_the_whole_workspace_without_matching_its_siblings() {
        let file = r"C:\test\member-42\资料\one\child.zip";
        let root = workspace(file, "资料/./one/child.zip").unwrap();
        assert_eq!(root, Path::new(r"C:\test\member-42"));
        assert!(Path::new(r"C:\test\member-42\another").starts_with(root));
        assert!(!Path::new(r"C:\test\member-420").starts_with(root));
        assert!(workspace(file, "../child.zip").is_err());
        assert!(workspace(r"C:\child.zip", "child.zip").is_err());
    }
}
