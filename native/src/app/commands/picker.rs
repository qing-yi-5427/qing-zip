use super::*;

impl Work {
    pub(super) fn choose_archives(&mut self, identify: bool, w: &Window, cx: &mut Context<Self>) {
        if self.form.is_some() || self.picking_archives {
            return;
        }
        self.picking_archives = true;
        // Capture the request before displaying the picker. Resolving the
        // selection later must not supersede an intervening tab choice.
        let choice = if identify {
            self.pending.request()
        } else {
            self.pending.begin_resolution()
        };
        let owner = (
            self.page,
            self.tab().map(Tab::target),
            self.pending.choice(),
        );
        let pick = if identify {
            desktop::home_intake::try_pick_home_files
        } else {
            desktop::try_pick_files
        };
        self.background(
            w,
            cx,
            // Complete through the same callback on errors and cancellation
            // so the next request can always display a new picker.
            move || Ok(pick()),
            move |v, result, w, cx| {
                v.picking_archives = false;
                let paths = result.unwrap_or_else(|error| {
                    v.notify(error, cx);
                    Vec::new()
                });
                if !identify {
                    if paths.is_empty() {
                        v.pending.resolved(paths, choice);
                    } else {
                        v.enqueue_chosen(paths, choice, w, cx);
                    }
                    return;
                }
                if paths.is_empty() {
                    return;
                }
                // Smart intake owns its review sheet. It cannot become a
                // child of another draft and later close that draft.
                if v.form.is_some()
                    || v.popup.is_some()
                    || v.panel_return.is_some()
                    || owner != (v.page, v.tab().map(Tab::target), v.pending.choice())
                {
                    v.notify("窗口内容已变化，请重新选择文件。", cx);
                    return;
                }
                v.intake(paths, w, cx);
            },
        );
    }
}
