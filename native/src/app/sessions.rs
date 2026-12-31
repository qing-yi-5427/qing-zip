//! Connect background ownership to tab lifetime. A nested-open receipt does
//! not make a workspace disposable after the first successful listing.
mod closing;
mod editor;
pub(super) use editor::EditorSave;

use super::*;
use desktop::nested::{self, ClosePlan, CloseTab};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct SessionFlow {
    fresh: HashMap<u64, String>,
    changed: HashSet<u64>,
    revision: u64,
    pub(super) close: Option<CloseState>,
    pub(super) editor: Option<EditorSave>,
    notices: VecDeque<String>,
    announcing: bool,
}

#[derive(Clone)]
pub(super) struct CloseRequest {
    pub(super) tabs: Vec<CloseTab>,
    pub(super) keep: Option<u64>,
    pub(super) exit: bool,
}

pub(super) struct CloseState {
    restore_strip: bool,
    pub(super) request: CloseRequest,
    pub(super) plan: Option<ClosePlan>,
    pub(super) phase: ClosePhase,
}

pub(super) enum ClosePhase {
    Reviewing,
    Asking,
    Saving { path: String, editor: Option<u64> },
    Waiting { editor: Option<u64> },
}

fn listing_session(intent: &Intent) -> Option<u64> {
    match intent {
        Intent::Browse(open) if open.refresh.is_none() => open.nested.as_ref().map(|v| v.0),
        _ => None,
    }
}

impl Work {
    pub(super) fn session_dirty(&self, id: u64) -> bool {
        self.session_flow.changed.contains(&id)
    }

    pub(super) fn sync_session_marks(&mut self, cx: &mut Context<Self>) {
        self.session_flow.revision = self.session_flow.revision.wrapping_add(1);
        if !nested::has_sessions() {
            self.session_flow.changed.clear();
            return;
        }
        let revision = self.session_flow.revision;
        let task = cx
            .background_executor()
            .spawn(async { nested::changed_ids() });
        cx.spawn(async move |this, cx| {
            if let Ok(marked) = task.await {
                let _ = this.update(cx, |v, cx| {
                    let flow = &mut v.session_flow;
                    if flow.revision == revision && flow.changed != marked {
                        flow.changed = marked;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn nested_opened(
        &mut self,
        job_id: u64,
        choice: Option<navigation::Choice>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(job) = self.job(job_id) else { return };
        let value = &job.receipt;
        let (Some(path), Some(id), Some(member)) = (
            value["path"].as_str(),
            value["id"].as_u64(),
            value["member"].as_str(),
        ) else {
            self.error(
                "未收到内层压缩包的会话信息。请在“编辑中的文件”检查副本。",
                cx,
            );
            return;
        };
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|t| t.nested.as_ref().is_some_and(|n| n.0 == id))
        {
            if self.can_focus_open(choice) {
                self.activate(tab.id, w, cx);
            }
            return;
        }
        let path = path.to_owned();
        let member = member.to_owned();
        let created = value["created"] == true;
        if value["dirty"] == true {
            self.session_flow.changed.insert(id);
        }
        if created {
            self.session_flow.fresh.insert(id, path.clone());
        }
        self.start(
            Ticket::listing(&path, None, None, false),
            Intent::Browse(jobs::Opening {
                nested: Some((id, member)),
                queued: choice,
                ..Default::default()
            }),
            w,
            cx,
        );
    }

    pub(super) fn nested_loaded(&mut self, info: &jobs::Opening) {
        if let Some((id, _)) = &info.nested {
            self.session_flow.fresh.remove(id);
            nested::accept_opened(*id);
        }
    }

    pub(super) fn release_failed_listing(&mut self, job_id: u64, cx: &mut Context<Self>) {
        let id = self
            .job(job_id)
            .and_then(|j| j.retry.as_ref())
            .and_then(|(_, intent)| listing_session(intent));
        if let Some(id) = id {
            self.release_provisional(id, cx);
        }
    }

    pub(super) fn release_unstarted_listing(&mut self, intent: &Intent, cx: &mut Context<Self>) {
        if let Some(id) = listing_session(intent) {
            self.release_provisional(id, cx);
        } else if matches!(intent, Intent::Saved) {
            self.abandon_session_close();
        }
    }

    fn release_provisional(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(path) = self.session_flow.fresh.get(&id) else {
            return;
        };
        if self.tabs.iter().any(|tab| tab.path == *path)
            || self.jobs.iter().any(|j| j.running() && j.path == *path)
        {
            return;
        }
        let Some(path) = self.session_flow.fresh.remove(&id) else {
            return;
        };
        self.clear_session_retries(&[id]);
        let task = cx
            .background_executor()
            .spawn(async move { nested::release_after_listing(id, &path).await });
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update(cx, |v, cx| v.notify(e, cx));
            }
        })
        .detach();
    }

    pub(super) fn clear_session_retries(&mut self, ids: &[u64]) {
        for id in ids {
            self.session_flow.changed.remove(id);
            self.session_flow.fresh.remove(id);
        }
        for job in &mut self.jobs {
            if matches!(job.recovery_source, jobs::RecoverySource::InnerZip { session, .. }
                if ids.contains(&session))
                || job
                    .retry
                    .as_ref()
                    .and_then(|(_, intent)| listing_session(intent))
                    .is_some_and(|id| ids.contains(&id))
            {
                job.retry = None;
            }
        }
    }

    pub(super) fn session_written(
        &mut self,
        id: u64,
        success: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        EditorSave::record(
            &mut self.session_flow.editor,
            id,
            success && !self.closing,
            &job.receipt,
        );
        // A failed outer write may still have committed one or more inner
        // parents. Only these paths may be stale in other windows.
        for path in job.receipt["written_parents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !self.session_flow.notices.iter().any(|p| p == path) {
                self.session_flow.notices.push_back(path.to_owned());
            }
        }
        if let Some(close) = &mut self.session_flow.close
            && let ClosePhase::Saving { path, editor } = &close.phase
            && path == &job.path
        {
            if success && !self.closing {
                close.phase = ClosePhase::Waiting { editor: *editor };
            } else {
                self.session_flow.close = None;
            }
        }
        self.sync_session_marks(cx);
        if !self.session_flow.announcing && !self.session_flow.notices.is_empty() {
            self.session_flow.announcing = true;
            self.announce_parent(w, cx);
        }
    }

    fn announce_parent(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.session_flow.notices.pop_front() {
            dispatch::archive_changed(&path, cx);
            // GPUI coalesces writes to the same global in one effect cycle.
            // Let each observer consume its path before publishing the next.
            cx.defer_in(w, |v, w, cx| v.announce_parent(w, cx));
        } else {
            self.session_flow.announcing = false;
            self.advance(w, cx);
        }
    }
}
