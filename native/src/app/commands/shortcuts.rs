use super::*;

fn motion(key: &str) -> Option<Move> {
    Some(match key {
        "up" => Move::Up,
        "down" => Move::Down,
        "left" => Move::Left,
        "right" => Move::Right,
        "pageup" => Move::PageUp,
        "pagedown" => Move::PageDown,
        "home" => Move::Home,
        "end" => Move::End,
        _ => return None,
    })
}

fn suppress_repeat(key: &str, m: Modifiers, held: bool) -> bool {
    held && (m.alt || motion(key).is_none())
}

fn consume(w: &mut Window, cx: &mut Context<Work>) {
    cx.stop_propagation();
    w.prevent_default();
}

fn context_key(key: &str, m: Modifiers) -> bool {
    !m.control && !m.alt && (key == "menu" || key == "f10" && m.shift)
}

// Text editing retains its other Ctrl chords, including Ctrl+Shift+W.
// A filter can close only the current visible archive, never every tab.
fn filter_tab_key(key: &str, m: Modifiers, browsing: bool) -> bool {
    m.control && !m.alt && !m.platform && (key == "tab" || key == "w" && !m.shift && browsing)
}

#[derive(Debug, PartialEq)]
enum RowKey {
    Move(Move),
    Select,
    Locate,
    Open(Action),
    Menu,
    Type(bool),
}

/// Handle modifiers before dispatching global Ctrl shortcuts. A cursor is not
/// necessarily selected. Only selection commands may change the current set.
fn row_key(key: &str, m: Modifiers) -> Option<RowKey> {
    if m.platform || m.control && m.alt {
        return None;
    }
    if m.alt {
        return (!m.shift && matches!(key, "+" | "-")).then_some(RowKey::Type(key == "+"));
    }
    if let Some(direction) = motion(key) {
        return Some(RowKey::Move(direction));
    }
    if context_key(key, m) {
        return Some(RowKey::Menu);
    }
    Some(match key {
        "space" if m.control || m.shift => RowKey::Select,
        "space" => RowKey::Open(Action::Preview),
        "enter" if m.control => RowKey::Locate,
        "enter" => RowKey::Open(Action::Enter),
        _ => return None,
    })
}

fn adjacent_tab(key: &str, active: usize, count: usize) -> Option<usize> {
    if active >= count {
        return None;
    }
    match key {
        "left" => Some((active + count - 1) % count),
        "right" => Some((active + 1) % count),
        "home" => Some(0),
        "end" => Some(count - 1),
        _ => None,
    }
}

impl Work {
    pub(in crate::app) fn tab_key(
        &mut self,
        id: u64,
        focus: &FocusHandle,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.form.is_some()
            || self.popup.is_some()
            || self.panel_return.is_some()
            || self.closing
            || self.writing()
        {
            return;
        }
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        if w.mouse_position().y < px(48.) {
            self.tab_hint_dismissed
                .get_or_insert((id, w.mouse_position()));
        }
        // Delete on the tab strip must never escape to the member or archive.
        if key == "delete" {
            consume(w, cx);
            if !m.modified() && !e.is_held {
                self.act(Action::CloseTab(id), w, cx);
            }
            return;
        }
        if m.control || m.platform || m.alt {
            return;
        }
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        if let Some(next) = adjacent_tab(key, index, self.tabs.len()) {
            consume(w, cx);
            self.act(Action::Tab(self.tabs[next].id), w, cx);
            w.focus(focus);
        } else if context_key(key, m) {
            consume(w, cx);
            if !e.is_held {
                self.act(Action::Tab(id), w, cx);
                self.act(Action::Menu(Menu::Tab), w, cx);
            }
        } else if matches!(key, "enter" | "space" | "escape") {
            consume(w, cx);
            if !e.is_held {
                self.act(Action::Tab(id), w, cx);
            }
        }
    }

    pub(crate) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        use Action as A;
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        if suppress_repeat(key, m, e.is_held) {
            consume(w, cx);
            return;
        }
        if key == "escape"
            && self.browsing()
            && self.form.is_none()
            && self.popup.is_none()
            && self.tab().is_some_and(|tab| tab.horizontal.cancel())
        {
            consume(w, cx);
            cx.notify();
            return;
        }
        if key == "escape"
            && self.form.is_none()
            && self.popup.is_none()
            && let Some(tab) = self.tab_mut()
            && let Some(old) = tab.viewport.zooming.take()
        {
            tab.icon_size = old;
            consume(w, cx);
            cx.notify();
            return;
        }
        if key == "escape" && self.popup.is_none() && self.undo_checks() {
            consume(w, cx);
            cx.notify();
            return;
        }
        if key == "escape" && self.drag.active() {
            consume(w, cx);
            self.cancel_gesture();
            return;
        }
        if self.popup.is_some() {
            consume(w, cx);
            self.menu_key(key, w, cx);
            return;
        }
        if self.closing || self.writing() || m.platform || m.control && m.alt {
            return;
        }
        if let Some(filters) = &self.filters {
            let search = filters.files.read(cx);
            let tools = filters.tools.read(cx);
            if search.focused(w) || tools.focused(w) {
                if search.composing() || tools.composing() {
                    return;
                }
                if key == "down" && !m.modified() && search.focused(w) && !search.value().is_empty()
                {
                    consume(w, cx);
                    self.focus_search_result(w, cx);
                    return;
                } else if key == "f" && m.control {
                    consume(w, cx);
                    self.act(A::Find, w, cx);
                    return;
                }
                if self.form.is_some()
                    || self.panel_return.is_some()
                    || !filter_tab_key(key, m, self.browsing())
                {
                    return;
                }
            }
        }
        if self.editing(w, cx) {
            return;
        }
        if key == "tab" && !m.control && !m.alt {
            consume(w, cx);
            self.tree_cursor = None;
            if m.shift {
                w.focus_prev()
            } else {
                w.focus_next()
            }
            return;
        }
        if self.form.is_some() {
            if self.sources_key(key, m, w, cx) {
                consume(w, cx);
                return;
            }
            if !m.modified()
                && let Some(action) = self.folder_key(key)
            {
                consume(w, cx);
                self.act(action, w, cx);
                return;
            }
            if !m.control && !m.shift && !m.alt && self.preview_key(key, w, cx) {
                consume(w, cx);
                return;
            }
            let action = match key {
                "escape" => A::Dismiss,
                "enter" if !m.alt && !m.shift && !self.destructive_dialog() => A::Submit,
                "v" if m.control => A::Dialog("paste"),
                "up" | "down" | "pageup" | "pagedown" | "home" | "end" => {
                    self.table_key(key, m.modified(), cx);
                    consume(w, cx);
                    return;
                }
                _ => return,
            };
            consume(w, cx);
            self.act(action, w, cx);
            return;
        }
        if self.shell || self.panel_return.is_some() {
            if key == "escape" {
                consume(w, cx);
                self.act(
                    if self.panel_return.is_some() {
                        A::Hide
                    } else {
                        A::Exit
                    },
                    w,
                    cx,
                );
            }
            return;
        }
        if !m.modified()
            && match self.page {
                Page::Settings => self.settings_scroll.scroll_key(key),
                Page::Tools => self.tools_scroll.scroll_key(key),
                _ => false,
            }
        {
            consume(w, cx);
            cx.notify();
            return;
        }
        let browsing = self.browsing();
        if browsing && let Some(action) = row_key(key, m) {
            consume(w, cx);
            self.row_key(action, m, w, cx);
            return;
        }
        let action = if m.control {
            match key {
                "o" => A::Open,
                "l" => A::OpenPath,
                "n" => A::Create,
                "f" => A::Find,
                "," => A::Page(Page::Settings),
                "v" => {
                    self.paste(w, cx);
                    consume(w, cx);
                    return;
                }
                "w" if m.shift => A::CloseAll,
                "w" if browsing => A::CloseCurrent,
                "tab" if !self.tabs.is_empty() => {
                    let n = self.tabs.len();
                    let i = self
                        .tabs
                        .iter()
                        .position(|t| Some(t.id) == self.active)
                        .unwrap_or(0);
                    A::Tab(self.tabs[(i + if m.shift { n - 1 } else { 1 }) % n].id)
                }
                _ if !browsing => return,
                "a" => A::SelectAll,
                "i" => A::Invert,
                "b" => A::Navigate(Nav::Flat),
                "r" => A::Refresh,
                "e" => A::Extract,
                "t" => A::Test,
                "delete" => A::Recycle,
                "m" if m.shift => A::Comment,
                "s" if m.shift => A::SaveAs,
                "s" => A::SaveNested,
                "c" if m.shift => A::CopyPath,
                "c" => A::CopyFiles,
                "+" | "=" => A::ZoomIcons(16),
                "-" => A::ZoomIcons(-16),
                _ => return,
            }
        } else if m.alt {
            match key {
                _ if !browsing => return,
                "left" => A::Navigate(Nav::Back),
                "right" => A::Navigate(Nav::Forward),
                "up" => A::Navigate(Nav::Up),
                "down" => A::Menu(Menu::Extract),
                "enter" => A::SelectedInfo,
                _ => return,
            }
        } else {
            match key {
                "f1" => A::About,
                "f5" => A::Page(Page::Settings),
                "f7" => A::Tree,
                "f6" => A::Tool("files"),
                "f10" => A::Menu(Menu::Main),
                _ if !browsing => return,
                "f2" => A::Rename,
                "f3" => A::Find,
                "f4" => A::CloseCurrent,
                "backspace" => A::Navigate(Nav::Up),
                "delete" => A::Delete,
                "insert" => A::Add,
                "escape" if !self.query(cx).is_empty() => A::Clear,
                "escape" => A::ClearSelection,
                "+" => A::Mask(true),
                "-" => A::Mask(false),
                _ => return,
            }
        };
        consume(w, cx);
        let keep_strip =
            matches!(action, A::Tab(_)) && self.tab_strip.as_ref().is_some_and(|f| f.is_focused(w));
        self.act(action, w, cx);
        if keep_strip {
            self.focus_tab_strip(w);
        }
    }

    fn row_key(&mut self, key: RowKey, m: Modifiers, w: &mut Window, cx: &mut Context<Self>) {
        if !self.prefs.tree {
            self.tree_cursor = None;
        }
        if let RowKey::Move(direction) = key {
            self.move_cursor(direction, m, cx);
            return;
        }
        if let Some(i) = self.tree_cursor {
            if matches!(key, RowKey::Open(Action::Enter))
                && let Some(target) = self.tab().and_then(|tab| tab.tree_target(i))
            {
                self.act(Action::TreeRow(target), w, cx);
            }
            return;
        }
        let width = self.body_width();
        let Some(tab) = self.tab_mut().filter(|t| !t.pending) else {
            return;
        };
        let b = tab.browser();
        let at = b.cursor().or_else(|| b.selected_indices().next());
        if let RowKey::Open(action) = key {
            if let Err(error) = self.open_member(action, at, w, cx) {
                self.error(error, cx);
            }
            cx.notify();
            return;
        }
        if b.is_empty() {
            return;
        }
        let i = at.unwrap_or(0);
        match key {
            RowKey::Select => {
                tab.browser_mut().select(i, m.control, m.shift);
                navigation::reveal_row(&tab.scroll, i / tab.columns(width), tab.row_height());
                self.pending.chosen();
                cx.notify();
            }
            RowKey::Locate if (b.flat() || !b.query().is_empty()) && at.is_some() => {
                self.act(Action::Navigate(Nav::Locate(i)), w, cx);
            }
            RowKey::Menu => {
                tab.browser_mut().context_select(i);
                let columns = tab.columns(width);
                let row = i / columns;
                navigation::reveal_row(&tab.scroll, row, tab.row_height());
                let point = {
                    let state = tab.scroll.0.borrow();
                    let bounds = state.base_handle.bounds();
                    let h = px(tab.row_height());
                    let y = bounds.top() + state.base_handle.offset().y + h * (row + 1);
                    let x = bounds.left()
                        + px(48.)
                        + bounds.size.width * (i % columns) / columns as f32;
                    point(x, y.clamp(bounds.top(), bounds.bottom()))
                };
                self.menu(Menu::Selection, point, w, cx);
            }
            RowKey::Type(on) => {
                tab.browser_mut().focus(i);
                self.act(Action::SelectType(on), w, cx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Action, Modifiers, Move, RowKey, adjacent_tab, filter_tab_key, row_key, suppress_repeat,
    };

    #[test]
    fn workspace_filters_only_yield_tab_navigation_and_visible_close() {
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        let reverse = Modifiers {
            shift: true,
            ..ctrl
        };
        for browsing in [true, false] {
            assert!(filter_tab_key("tab", ctrl, browsing));
            assert!(filter_tab_key("tab", reverse, browsing));
            assert!(!filter_tab_key("tab", Modifiers::default(), browsing));
            assert!(!filter_tab_key(
                "tab",
                Modifiers { alt: true, ..ctrl },
                browsing
            ));
            assert!(!filter_tab_key(
                "tab",
                Modifiers {
                    platform: true,
                    ..ctrl
                },
                browsing
            ));
            assert!(!filter_tab_key("w", reverse, browsing));
            for key in ["a", "v", "e", "delete", "s", "t"] {
                assert!(!filter_tab_key(key, ctrl, browsing));
            }
        }
        assert!(filter_tab_key("w", ctrl, true));
        assert!(!filter_tab_key("w", ctrl, false));
    }

    #[test]
    fn navigation_with_ctrl_and_shift_still_reaches_the_view() {
        for (key, movement) in [
            ("left", Move::Left),
            ("right", Move::Right),
            ("up", Move::Up),
            ("down", Move::Down),
            ("pageup", Move::PageUp),
            ("pagedown", Move::PageDown),
            ("home", Move::Home),
            ("end", Move::End),
        ] {
            for (control, shift) in [(true, false), (true, true), (false, true), (false, false)] {
                let m = Modifiers {
                    control,
                    shift,
                    ..Default::default()
                };
                assert_eq!(row_key(key, m), Some(RowKey::Move(movement)));
                assert!(!suppress_repeat(key, m, true));
            }
        }
    }

    #[test]
    fn opening_locating_and_selecting_are_distinct_commands() {
        let none = Modifiers::default();
        let ctrl = Modifiers {
            control: true,
            ..none
        };
        let alt = Modifiers { alt: true, ..none };
        let shift = Modifiers {
            shift: true,
            ..none
        };
        assert_eq!(row_key("enter", none), Some(RowKey::Open(Action::Enter)));
        assert_eq!(row_key("space", none), Some(RowKey::Open(Action::Preview)));
        assert_eq!(row_key("space", ctrl), Some(RowKey::Select));
        assert_eq!(row_key("space", shift), Some(RowKey::Select));
        assert_eq!(row_key("enter", ctrl), Some(RowKey::Locate));
        assert_eq!(row_key("menu", none), Some(RowKey::Menu));
        assert_eq!(row_key("f10", shift), Some(RowKey::Menu));
        assert_eq!(row_key("f10", none), None);
        assert_eq!(row_key("+", alt), Some(RowKey::Type(true)));
        assert_eq!(row_key("-", alt), Some(RowKey::Type(false)));
        assert_eq!(row_key("+", ctrl), None);
        assert_eq!(row_key("down", alt), None);
        assert_eq!(row_key("enter", Modifiers { alt: true, ..ctrl }), None);
    }

    #[test]
    fn held_keys_cannot_cross_confirmation_or_tab_boundaries() {
        let none = Modifiers::default();
        for key in [
            "enter", "space", "menu", "tab", "delete", "escape", "f4", "f10", "w", "v",
        ] {
            assert!(!suppress_repeat(key, none, false));
            assert!(suppress_repeat(key, none, true));
            assert!(suppress_repeat(
                key,
                Modifiers {
                    control: true,
                    ..none
                },
                true
            ));
        }
        assert!(suppress_repeat(
            "down",
            Modifiers { alt: true, ..none },
            true
        ));
    }

    #[test]
    fn tab_motion_wraps_and_rejects_closed_tabs() {
        assert_eq!(adjacent_tab("left", 0, 4), Some(3));
        assert_eq!(adjacent_tab("right", 3, 4), Some(0));
        assert_eq!(adjacent_tab("home", 2, 4), Some(0));
        assert_eq!(adjacent_tab("end", 1, 4), Some(3));
        assert_eq!(adjacent_tab("right", 0, 1), Some(0));
        assert_eq!(adjacent_tab("left", 0, 0), None);
        assert_eq!(adjacent_tab("delete", 0, 1), None);
        assert_eq!(adjacent_tab("end", 2, 2), None);
    }
}
