//! Text keys belong only to the focused document. Leave Tab, Escape,
//! IME composition in fields and the sheet's other controls untouched.
use super::*;

impl TextPane {
    fn vertical(&mut self, scroll: &UniformListScrollHandle, key: &str, extend: bool, w: &Window) {
        let x = self
            .selection
            .preferred_x
            .map(px)
            .unwrap_or_else(|| self.caret_x(w));
        let step = if matches!(key, "pageup" | "pagedown") {
            navigation::page(scroll, ROW).saturating_sub(1).max(1)
        } else {
            1
        };
        let old = self.row();
        let row = if matches!(key, "up" | "pageup") {
            old.saturating_sub(step)
        } else {
            (old + step).min(self.view.len() - 1)
        };
        let target = if row == old {
            if row == 0 && matches!(key, "up" | "pageup") {
                0
            } else {
                self.view.text().len()
            }
        } else {
            self.view
                .source_offset(row, self.shape(row, w).closest_index_for_x(x))
        };
        self.selection.place(target, extend);
        self.selection.preferred_x = Some(f32::from(x));
        self.at_end(row);
    }

    fn horizontal(&mut self, key: &str, extend: bool, control: bool) {
        let head = self.selection.head();
        let row = self.row();
        let span = self.selection.span();
        let target = match key {
            "home" if control => 0,
            "end" if control => self.view.text().len(),
            "home" => self.view.bytes_in(row).start,
            "end" => self.view.bytes_in(row).end,
            "left" if !extend && !span.is_empty() => span.start,
            "right" if !extend && !span.is_empty() => span.end,
            "left" if control => self.view.previous_word(head),
            "right" if control => self.view.next_word(head),
            _ => self.view.step(head, key == "left"),
        };
        self.selection.place(target, extend);
        self.trailing = false;
        if key == "end" && !control {
            self.at_end(row);
        }
    }
}

impl Work {
    pub(super) fn text_key(
        &mut self,
        scope: u64,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((scroll, pane)) = self.text_target(scope) else {
            return;
        };
        let m = e.keystroke.modifiers;
        if !pane.focus.is_focused(w) || m.alt || m.platform {
            return;
        }
        let key = e.keystroke.key.as_str();
        let copy = matches!(key, "c" | "insert") && m.control && !m.shift;
        let mut follow = false;
        match key {
            "a" if m.control && !m.shift => {
                pane.end_drag();
                pane.selection.select_all(pane.view.text().len());
                pane.trailing = false;
            }
            "left" | "right" | "home" | "end" => {
                pane.end_drag();
                pane.horizontal(key, m.shift, m.control);
                follow = true;
            }
            "up" | "down" | "pageup" | "pagedown" => {
                pane.end_drag();
                pane.vertical(&scroll, key, m.shift, w);
                follow = true;
            }
            "enter" | "space" => {}
            "v" | "x" if m.control => {}
            _ if copy => {}
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
        if copy {
            if !e.is_held && !pane.selection.span().is_empty() {
                pane.end_drag();
                self.act(Action::Dialog("copy-preview"), w, cx);
            }
            return;
        }
        if follow {
            reveal_row(&scroll, pane.row(), ROW);
        }
        cx.notify();
    }
}
