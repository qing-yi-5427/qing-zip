//! A write reaches descendants of the selected session and every ancestor.
//! A dirty sibling of the selected branch is deliberately outside this set.
use super::{key, opening::display_parent, registry, Session};
use std::{collections::BTreeMap, path::Path};

pub struct WritebackReview {
    selected: u64,
    changes: Vec<(u64, u64)>,
    pub member: String,
    pub origin: String,
    pub nested_parent: bool,
    pub additional: Vec<(String, String)>,
}

/// Called by an explicit user action. Never wait on a running save or touch
/// the file system on the window thread.
pub fn review_writeback(id: u64, path: &str) -> Result<WritebackReview, String> {
    let sessions = registry()
        .try_lock()
        .map_err(|_| "正在更新编辑会话，请稍后重试。")?;
    if !sessions
        .get(&id)
        .is_some_and(|s| s.archive.path() == Path::new(path))
    {
        return Err("工作副本已变化，请重新选择。".into());
    }
    WritebackReview::capture(id, &sessions)
}

fn changes(sessions: &BTreeMap<u64, Session>, pending: &[u64]) -> Vec<(u64, u64)> {
    pending
        .iter()
        .filter_map(|&id| {
            let s = &sessions[&id];
            // The user confirms the editor's on-disk copy. External edits are
            // checked again by external_changed at submission, never auto-saved.
            (s.dirty && s.editor.is_none()).then_some((id, s.edit_generation))
        })
        .collect()
}

impl WritebackReview {
    pub(super) fn capture(id: u64, sessions: &BTreeMap<u64, Session>) -> Result<Self, String> {
        let pending = order(sessions, id)?;
        let selected = &sessions[&id];
        let changes = changes(sessions, &pending);
        let additional = changes
            .iter()
            .filter(|(other, _)| *other != id)
            .map(|(other, _)| {
                let s = &sessions[other];
                (s.member.clone(), display_parent(sessions, &s.parent))
            })
            .collect();
        Ok(Self {
            selected: id,
            member: selected.member.clone(),
            origin: display_parent(sessions, &selected.parent),
            nested_parent: pending.last() != Some(&id),
            changes,
            additional,
        })
    }

    pub(super) fn check(
        &self,
        id: u64,
        sessions: &BTreeMap<u64, Session>,
        pending: &[u64],
    ) -> Result<(), String> {
        if self.selected == id && self.changes == changes(sessions, pending) {
            Ok(())
        } else {
            Err("待写回的内容已变化。请重新打开写回窗口，核对各层修改。".into())
        }
    }
}

/// Children first, then the selected session, then its enclosing archives.
/// Use the exact same order for review and execution.
pub(super) fn order(sessions: &BTreeMap<u64, Session>, id: u64) -> Result<Vec<u64>, String> {
    let paths: BTreeMap<_, _> = sessions
        .iter()
        .map(|(&id, s)| (s.path_key.as_str(), id))
        .collect();
    let mut children = BTreeMap::<_, Vec<_>>::new();
    let mut parents = BTreeMap::new();
    for (&child, s) in sessions {
        if let Some(&parent) = paths.get(key(&s.parent).as_str()) {
            children.entry(parent).or_default().push(child);
            parents.insert(child, parent);
        }
    }
    let mut pending = vec![id];
    let mut i = 0;
    while i < pending.len() {
        if let Some(ids) = children.get(&pending[i]) {
            pending.extend_from_slice(ids);
        }
        if pending.len() > sessions.len() {
            return Err("内层压缩包的来源关系异常，请检查工作副本。".into());
        }
        i += 1;
    }
    pending.reverse();
    let mut current = id;
    while let Some(&parent) = parents.get(&current) {
        if pending.len() >= sessions.len() {
            return Err("内层压缩包的来源关系异常，请检查工作副本。".into());
        }
        pending.push(parent);
        current = parent;
    }
    Ok(pending)
}
