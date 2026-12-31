//! One registry read for editor status, parent provenance and close targets.
//! The UI keeps tab ids. Private working paths are internal only.
use super::{key, opening::display_parent, registry, view, Session, View};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone)]
pub struct Summary {
    pub item: View,
    pub origin: String,
    pub editor_state: Option<String>,
    pub launcher_exited: bool,
}

fn summary(id: u64, session: &Session, active: &BTreeMap<u64, Session>) -> Summary {
    Summary {
        item: view(id, session),
        origin: display_parent(active, &session.parent),
        editor_state: session
            .editor
            .as_ref()
            .map(|editor| editor.state().unwrap_or("handoff").to_owned()),
        launcher_exited: session.editor.as_ref().is_some_and(|e| e.launcher_exited()),
    }
}

/// Background snapshot for tab indicators. Never poll editor processes or
/// copy paths on the render thread.
pub fn changed_ids() -> Result<HashSet<u64>, String> {
    let active = registry().lock().map_err(|_| "无法读取编辑会话。")?;
    Ok(active
        .iter()
        .filter_map(|(&id, s)| (s.editor.is_none() && s.dirty).then_some(id))
        .collect())
}

pub fn summaries() -> Result<Vec<Summary>, String> {
    let active = registry().lock().map_err(|_| "无法读取编辑会话。")?;
    Ok(active
        .iter()
        .map(|(&id, s)| summary(id, s, &active))
        .collect())
}

#[derive(Clone)]
pub struct CloseTab {
    pub id: u64,
    pub path: String,
    pub session: Option<u64>,
    pub selected: bool,
}

#[derive(Clone)]
pub struct ClosePlan {
    pub tabs: Vec<u64>,
    pub sessions: Vec<Summary>,
    pub review: Option<std::sync::Arc<super::WritebackReview>>,
}

impl ClosePlan {
    pub fn next(&self) -> Option<&Summary> {
        self.sessions
            .iter()
            .find(|row| row.item.external)
            .or_else(|| self.sessions.iter().find(|row| row.item.dirty))
    }
    pub fn ids(&self) -> Vec<u64> {
        self.sessions.iter().map(|row| row.item.id).collect()
    }
}

/// Capture the intended set, not just the visible child tab. A "close
/// others" request must preserve every ancestor of the surviving tab.
pub fn plan_close(tabs: &[CloseTab], keep: Option<u64>, exit: bool) -> Result<ClosePlan, String> {
    let active = registry().lock().map_err(|_| "无法读取编辑会话。")?;
    let mut paths = Vec::with_capacity(tabs.len());
    for tab in tabs {
        let path = if let Some(id) = tab.session {
            match active.get(&id) {
                Some(s) if s.archive.path() == std::path::Path::new(&tab.path) => {
                    s.path_key.clone()
                }
                Some(_) => return Err("内层标签已变化，请重新选择。".into()),
                None => key(&tab.path),
            }
        } else {
            key(&tab.path)
        };
        paths.push((tab, path));
    }
    let mut protected = HashSet::new();
    if let Some(id) = keep {
        let mut path = paths
            .iter()
            .find(|(tab, _)| tab.id == id)
            .ok_or("待保留的标签已关闭。")?
            .1
            .clone();
        while protected.insert(path.clone()) {
            let Some(parent) = active.values().find(|s| s.path_key == path) else {
                break;
            };
            path = key(&parent.parent);
        }
    }
    let mut wanted = paths
        .iter()
        .filter(|(tab, path)| (exit || tab.selected) && !protected.contains(path))
        .map(|(_, p)| p.clone())
        .collect::<HashSet<_>>();
    let all = exit || (keep.is_none() && !tabs.is_empty() && tabs.iter().all(|tab| tab.selected));
    // Session ids are allocated only after the parent exists. Explicitly
    // descend to a fixed point to handle recovered workspaces as well.
    loop {
        let n = wanted.len();
        for s in active.values() {
            if (all || wanted.contains(&key(&s.parent))) && !protected.contains(&s.path_key) {
                wanted.insert(s.path_key.clone());
            }
        }
        if wanted.len() == n {
            break;
        }
    }
    let mut sessions = Vec::new();
    for (&id, s) in active
        .iter()
        .rev()
        .filter(|(_, s)| wanted.contains(&s.path_key))
    {
        if s.held() {
            return Err("文件管理窗口仍在使用内层压缩包。请先关闭相关窗口。".into());
        }
        sessions.push(summary(id, s, &active));
    }
    let tabs = paths
        .into_iter()
        .filter_map(|(tab, path)| wanted.contains(&path).then_some(tab.id))
        .collect();
    let mut plan = ClosePlan { tabs, sessions, review: None };
    if let Some(next) = plan.next() {
        plan.review = Some(std::sync::Arc::new(super::WritebackReview::capture(next.item.id, &active)?));
    }
    Ok(plan)
}
