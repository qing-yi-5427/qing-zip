use super::*;

fn load_page(key: &str, m: Modifiers) -> bool {
    matches!(key, "pagedown" | "page_down") && m.control && !m.shift && !m.alt && !m.platform
}

pub(super) fn motion(key: &str) -> Option<Move> {
    Some(match key {
        "left" => Move::Left,
        "right" => Move::Right,
        "up" => Move::Up,
        "down" => Move::Down,
        "pageup" | "page_up" => Move::PageUp,
        "pagedown" | "page_down" => Move::PageDown,
        "home" => Move::Home,
        "end" => Move::End,
        _ => return None,
    })
}

pub(super) fn scroll_for(motion: Move) -> ScrollStrategy {
    match motion {
        Move::Up | Move::Left | Move::PageUp | Move::Home => ScrollStrategy::Top,
        Move::Down | Move::Right | Move::PageDown | Move::End => ScrollStrategy::Bottom,
    }
}

// In GPUI 0.2.2, last_item_size.item contains the padded viewport.
pub(super) fn page_rows(handle: &UniformListScrollHandle, row_height: f32) -> usize {
    let viewport = f32::from(handle.0.borrow().base_handle.bounds().size.height);
    ((viewport / row_height) as usize).max(1)
}

impl Files {
    pub(super) fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if cx.has_active_drag() {
            if key == "escape" {
                cx.stop_active_drag(w);
            }
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        let m = event.keystroke.modifiers;
        if self.menu.is_some() {
            if !event.is_held || motion(key).is_some() {
                self.menu_key(key, w, cx);
            }
        } else if self.busy() {
            if key == "escape" && !event.is_held && self.running.is_some() {
                self.cancel(cx);
            }
        } else if let Some(form) = &self.form {
            if form.fields.iter().any(|field| field.read(cx).composing()) {
                return;
            }
            if let Sheet::Streams(list) = &form.sheet
                && let Some(command) = list.shortcut(event, w)
            {
                self.form_command(FormCmd::Stream(command), w, cx);
                cx.stop_propagation();
                w.prevent_default();
                return;
            }
            match key {
                "escape" => self.dismiss(w, cx),
                "tab" if m.shift => w.focus_prev(),
                "tab" => w.focus_next(),
                // Destructive dialogs require explicit activation of the
                // named confirmation control (by keyboard or pointer).
                "enter" if !event.is_held && !form.sheet.requires_confirmation() => {
                    self.form_command(FormCmd::Submit, w, cx)
                }
                _ => return,
            }
        } else {
            if self
                .panes
                .iter()
                .any(|p| p.path.read(cx).focused(w) || p.search.read(cx).focused(w))
            {
                return;
            }
            let i = self.active;
            let pane = &self.panes[i];
            // Only the pane owns this shortcut. Address and search edits,
            // menus, modal sheets and pending commands keep their own keys.
            if load_page(key, m)
                && let Some(page) = pane.focused_more()
            {
                if !event.is_held {
                    self.act(Action::Pane(i, page), w, cx);
                }
                cx.stop_propagation();
                w.prevent_default();
                return;
            }
            let cmd = |cmd| Action::Pane(i, cmd);
            if event.is_held && motion(key).is_none() {
                return;
            }
            let action = match key {
                "w" if m.control => {
                    if self.request_close(cx) {
                        w.remove_window();
                    }
                    return;
                }
                "f" if m.control => cmd(PaneCmd::FocusSearch),
                "l" if m.control => cmd(PaneCmd::Address),
                "o" if m.control => cmd(PaneCmd::ChooseArchive),
                "r" if m.control => cmd(PaneCmd::Refresh),
                "backspace" => cmd(pane.parent_command()),
                "up" if m.alt => cmd(pane.parent_command()),
                "left" if m.alt => cmd(PaneCmd::Back),
                "right" if m.alt => cmd(PaneCmd::Forward),
                "f5" => Action::Transfer(false),
                "f6" => Action::Transfer(true),
                "f7" => cmd(PaneCmd::New(true)),
                "n" if m.control && m.shift => cmd(PaneCmd::New(true)),
                "tab" => {
                    self.focus_pane(1 - i, w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                "escape" if pane.pending => cmd(PaneCmd::Stop),
                "escape" if pane.search_visible => cmd(PaneCmd::CloseSearch),
                _ if pane.pending => return,
                "a" if m.control => {
                    if let Some(place) = &mut self.panes[i].location {
                        both!(place,b=>b.select_all());
                    }
                    cx.notify();
                    cx.stop_propagation();
                    w.prevent_default();
                    return;
                }
                "i" if m.control => cmd(PaneCmd::Invert),
                "f10" if m.shift => Action::Menu(Menu::Pane(i)),
                "menu" | "contextmenu" | "apps" => Action::Menu(Menu::Pane(i)),
                "escape" => {
                    if let Some(place) = &mut self.panes[i].location {
                        both!(place,b=>b.clear_selection());
                    }
                    self.focus_pane(i, w, cx);
                    return;
                }
                "enter" | "space" if pane.tree_visible && pane.tree_cursor.is_some() => {
                    let at = pane.tree_cursor.unwrap();
                    cmd(if key == "space" {
                        PaneCmd::TreeToggle(at)
                    } else {
                        PaneCmd::TreeOpen(at)
                    })
                }
                "enter" | "space" => {
                    let Some(n) = pane.location.as_ref().and_then(Place::cursor) else {
                        return;
                    };
                    if key == "enter" {
                        cmd(PaneCmd::Activate(n))
                    } else {
                        cmd(PaneCmd::Toggle(n))
                    }
                }
                _ => {
                    let Some(motion) = motion(key) else {
                        return;
                    };
                    let rows = if pane.tree_cursor.is_some() && pane.tree_visible {
                        page_rows(&pane.tree, rows::TREE_HEIGHT)
                    } else {
                        page_rows(&pane.list, rows::FILE_HEIGHT)
                    };
                    if let Some(at) = pane.tree_cursor.filter(|_| pane.tree_visible) {
                        self.navigate(i, Nav::TreeMove(at, motion, rows), w, cx);
                    } else if let Some(place) = &mut self.panes[i].location
                        && let Some(at) =
                            both!(place,b=>b.move_cursor(motion,1,rows,m.control,m.shift))
                    {
                        self.panes[i].list.scroll_to_item(at, scroll_for(motion));
                        cx.notify();
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                    return;
                }
            };
            if let Action::Menu(menu @ Menu::Pane(_)) = action {
                // A keyboard invocation belongs to the active pane even if the
                // pointer is still over the opposite list or outside the app.
                let x = self.width * 0.5 * i as f32 + 12.;
                self.popup(menu, point(px(x), px(92.)), w, cx);
            } else {
                self.act(action, w, cx);
            }
        }
        cx.stop_propagation();
        w.prevent_default();
    }
}

#[cfg(test)]
mod tests {
    use super::{Modifiers, load_page};

    #[test]
    fn paging_shortcut_keeps_plain_navigation_and_other_modifiers() {
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        for key in ["pagedown", "page_down"] {
            assert!(load_page(key, ctrl));
            assert!(!load_page(key, Modifiers::default()));
            assert!(!load_page(
                key,
                Modifiers {
                    shift: true,
                    ..ctrl
                }
            ));
            assert!(!load_page(key, Modifiers { alt: true, ..ctrl }));
            assert!(!load_page(
                key,
                Modifiers {
                    platform: true,
                    ..ctrl
                }
            ));
        }
        assert!(!load_page("down", ctrl));
        assert!(!load_page("pageup", ctrl));
    }
}
