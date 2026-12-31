use super::*;
use accesskit::ActionRequest;
pub(super) type Accessibility = qing_zip::ui::accessibility::Accessibility<Action>;
impl Work {
    pub fn access(
        &mut self,
        action: Option<ActionRequest>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(event) = action else {
            cx.notify();
            return;
        };
        let Some(cmd) = self.ax.command(&event, w, cx) else {
            return;
        };
        if event.action == accesskit::Action::Focus {
            match cmd {
                Action::Select(target, i) => {
                    if !target.current(self) || !self.scope_active(0) {
                        return;
                    }
                    let width = self.body_width();
                    if let Some(tab) = self.tab_mut().filter(|t| !t.pending && i < t.browser().len())
                        // Repeated SetFocus must keep the existing row identity.
                        && (tab.browser().cursor() == Some(i) || tab.browser_mut().focus(i))
                    {
                        reveal_row(&tab.scroll, i / tab.columns(width), tab.row_height());
                        self.focus_list(w, cx);
                    }
                    return;
                }
                Action::TreeRow(target) => {
                    if self.scope_active(0) && target.current(self) {
                        self.focus_list(w, cx);
                        self.tree_cursor = Some(target.row);
                    }
                    return;
                }
                Action::Focus(_) | Action::Find => {}
                _ => return,
            }
        }
        self.act(cmd, w, cx)
    }
}
