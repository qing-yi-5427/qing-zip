use super::*;
use navigation::TabClose;

impl Work {
    pub(in crate::app) fn close_requested(
        &mut self,
        ids: Vec<u64>,
        exit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_session_close(ids, None, exit, w, cx);
    }

    pub(in crate::app) fn close_others(
        &mut self,
        ids: Vec<u64>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(keep) = self.active else { return };
        self.begin_session_close(ids, Some(keep), false, w, cx);
    }

    fn begin_session_close(
        &mut self,
        ids: Vec<u64>,
        keep: Option<u64>,
        exit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_flow.close.is_some() || self.session_flow.editor.is_some() || self.writing()
        {
            self.notify("请先完成当前的保存或关闭操作。", cx);
            return;
        }
        if !exit && ids.is_empty() {
            return;
        }
        if self
            .tabs
            .iter()
            .filter(|t| exit || ids.contains(&t.id))
            .any(|tab| {
                self.jobs
                    .iter()
                    .any(|j| j.running() && instance::same_resolved_path(&j.path, &tab.path))
            })
        {
            self.notify("所选标签仍有任务运行。请先完成或取消任务。", cx);
            return;
        }
        let restore_strip = !exit && self.tab_strip.as_ref().is_some_and(|f| f.is_focused(w));
        if !exit && !nested::has_sessions() {
            self.remove_closed_tabs(ids, restore_strip, TabClose::Ordinary, w, cx);
            return;
        }
        if self.running() > 0 || desktop::jobs::running() || self.session_flow.announcing {
            self.notify("请在归档任务结束后再关闭编辑会话。", cx);
            return;
        }
        let tabs = self
            .tabs
            .iter()
            .map(|tab| CloseTab {
                id: tab.id,
                path: tab.path.clone(),
                session: tab.nested.as_ref().map(|v| v.0),
                selected: exit || ids.contains(&tab.id),
            })
            .collect();
        self.session_flow.close = Some(CloseState {
            restore_strip,
            request: CloseRequest { tabs, keep, exit },
            plan: None,
            phase: ClosePhase::Reviewing,
        });
        self.review_session_close(None, w, cx);
    }

    pub(in crate::app) fn continue_session_close(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.session_flow.announcing {
            return true;
        }
        // A parent refresh can itself start another listing. The editor
        // service must be idle when it pins and checks the saved copy again.
        if self.session_flow.editor.is_some() {
            if self.running() != 0 {
                return true;
            }
            if let Some(save) = self.session_flow.editor.take() {
                self.complete_editor_save(save, w, cx);
                if self.form.is_some() {
                    return true;
                }
            }
        }
        let Some(close) = &mut self.session_flow.close else {
            return false;
        };
        if let ClosePhase::Waiting { editor } = close.phase
            && self.jobs.iter().all(|job| !job.running())
        {
            close.phase = ClosePhase::Reviewing;
            self.review_session_close(editor.map(|id| (id, false)), w, cx);
        }
        true
    }

    pub(in crate::app) fn abandon_session_close(&mut self) -> bool {
        self.session_flow
            .close
            .take()
            .is_some_and(|s| s.restore_strip)
    }

    pub(in crate::app) fn complete_session_close(
        &mut self,
        plan: ClosePlan,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.session_flow.close.take() else {
            return;
        };
        let ids = plan.ids();
        self.clear_session_retries(&ids);
        self.remove_closed_tabs(plan.tabs, state.restore_strip, TabClose::Cleanup, w, cx);
        if state.request.exit && !self.receiving_archives() && !self.pending_shell() {
            if self.request_close(w, cx) {
                w.remove_window();
            }
        } else {
            self.advance(w, cx);
        }
    }

    fn remove_closed_tabs(
        &mut self,
        mut ids: Vec<u64>,
        restore_strip: bool,
        reason: TabClose,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Never focus a doomed tab between removals or start work against a
        // workspace already detached by the successful close operation.
        ids.sort_by_key(|id| Some(*id) == self.active);
        for id in ids {
            self.retire_tab(id, reason, w, cx);
        }
        // activate() restores the adjacent archive's list cursor. A close
        // on the strip must route the next key to the strip, not that row.
        if restore_strip {
            self.focus_tab_strip(w);
        }
    }
}
