use super::*;

fn can_apply(started: u64, current: u64, foreground: bool, blocked: bool) -> bool {
    started == current && foreground && !blocked
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Probe {
    Unchanged,
    Changed,
    ManualOnly,
    Recheck,
}

impl Probe {
    fn classify(result: Result<bool, String>) -> Self {
        match result {
            Ok(false) => Self::Unchanged,
            Ok(true) => Self::Changed,
            Err(reason) if reason == file_workspace::MANUAL_REFRESH_ONLY => Self::ManualOnly,
            // On a local error, refresh once to invalidate missing or unreadable rows.
            Err(_) => Self::Recheck,
        }
    }
}

fn first_visible(list: &UniformListScrollHandle) -> usize {
    let state = list.0.borrow();
    (-f32::from(state.base_handle.offset().y) / rows::FILE_HEIGHT) as usize
}

impl Files {
    // A blur and reactivation may both occur before a slow metadata lookup
    // or the ensuing directory read completes. Check each handoff separately.
    pub(super) fn accepts_watch(&self, activation: u64, w: &Window) -> bool {
        can_apply(
            activation,
            self.watch,
            w.is_window_active(),
            self.busy() || self.form.is_some() || self.menu.is_some(),
        )
    }

    /// Poll only foreground panes. Probing never rereads file contents and
    /// does not refresh a form, a pending request or a newly navigated pane.
    pub(super) fn schedule_watch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.watch += 1;
        if !w.is_window_active() {
            return;
        }
        let watch = self.watch;
        cx.spawn_in(w, async move |this, cx| {
            loop {
                let keep = this
                    .update_in(cx, |v, w, cx| {
                        if watch != v.watch || !w.is_window_active() {
                            return false;
                        }
                        for i in 0..2 {
                            v.probe(i, w, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
                Timer::after(Duration::from_secs(2)).await;
            }
        })
        .detach();
    }

    fn probe(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.form.is_some() || self.menu.is_some() {
            return;
        }
        let pane = &mut self.panes[i];
        if !pane.auto_refresh || pane.probe_failed || pane.probing || pane.pending {
            return;
        }
        let Some(Place::Local(view)) = &pane.location else {
            return;
        };
        if view.path().is_empty() || view.failed() {
            return;
        }
        let offset = first_visible(&pane.list);
        let view = view.clone();
        let seq = pane.epoch.load(Ordering::Acquire);
        let activation = self.watch;
        pane.probing = true;
        let task = cx
            .background_executor()
            .spawn(async move { view.changed(offset) });
        cx.spawn_in(w, async move |this, cx| {
            let changed = task.await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.panes[i].probing = false;
                let pane = &v.panes[i];
                if !pane.matches(seq)
                    || pane.pending
                    || !pane.auto_refresh
                    || !v.accepts_watch(activation, w)
                    || first_visible(&pane.list) != offset
                {
                    return;
                }
                match Probe::classify(changed) {
                    Probe::Unchanged => return,
                    Probe::Changed => {}
                    Probe::ManualOnly => {
                        v.panes[i].probe_failed = true;
                        cx.notify();
                        return;
                    }
                    Probe::Recheck => v.panes[i].probe_failed = true,
                }
                v.navigate(
                    i,
                    Nav::Refresh {
                        automatic: true,
                        reveal: None,
                    },
                    w,
                    cx,
                );
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Probe, can_apply, file_workspace, first_visible};
    use gpui::{UniformListScrollHandle, point, px};

    #[test]
    fn neither_pending_probe_nor_refresh_survives_a_new_activation() {
        let initial = 7;
        assert!(can_apply(initial, 7, true, false));
        assert!(!can_apply(initial, 7, true, true));
        assert!(!can_apply(initial, 8, false, false));
        assert!(!can_apply(initial, 9, true, false));
        assert!(can_apply(9, 9, true, false));
    }

    #[test]
    fn a_manual_only_location_never_falls_back_to_an_automatic_directory_read() {
        assert_eq!(Probe::classify(Ok(false)), Probe::Unchanged);
        assert_eq!(Probe::classify(Ok(true)), Probe::Changed);
        assert_eq!(
            Probe::classify(Err(file_workspace::MANUAL_REFRESH_ONLY.into())),
            Probe::ManualOnly
        );
        assert_eq!(Probe::classify(Err("目录已删除".into())), Probe::Recheck);
    }

    #[test]
    fn probe_begins_at_the_first_partially_visible_row() {
        let list = UniformListScrollHandle::new();
        for (offset, expected) in [
            (0., 0),
            (31.5, 0),
            (32., 1),
            (3215., 100),
            (3_199_920., 99_997),
        ] {
            list.0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), px(-offset)));
            assert_eq!(first_visible(&list), expected);
        }
    }
}
