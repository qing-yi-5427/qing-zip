use super::*;

impl Integration {
    fn dirty(&self) -> bool {
        self.catalog.dirty() > 0 || self.original_editor != self.editor
    }
    pub(super) fn can_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.busy.is_some() {
            return false;
        }
        if self.dirty() {
            self.review_scroll = ScrollArea::default();
            self.review = Some(Review::Close);
            self.generation = self.generation.wrapping_add(1);
            cx.notify();
            return false;
        }
        true
    }

    pub(super) fn menu(&self, menu: Menu) -> Option<&Result<MenuState, String>> {
        self.menus
            .iter()
            .find(|(key, _)| *key == menu)
            .map(|(_, result)| result)
    }

    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        self.catalog.search(self.search.read(cx).value());
        self.cursor = 0;
        self.list = UniformListScrollHandle::new();
        self.generation = self.generation.wrapping_add(1);
        cx.notify();
    }

    pub(super) fn act(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some()
            || (self.review.is_some() && !matches!(action, Action::Back | Action::Apply))
        {
            return;
        }
        self.notice.clear();
        self.problem = false;
        match action {
            Action::Page(section) => {
                if section != self.section {
                    self.section = section;
                    self.generation = self.generation.wrapping_add(1);
                    w.focus(&self.root);
                    self.refresh(w, cx);
                }
            }
            Action::Refresh => self.refresh(w, cx),
            Action::Menu(menu) if !self.isolated => {
                if let Some(Ok(state)) = self.menu(menu) {
                    self.review = Some(Review::Menu(menu, state.clone()));
                }
            }
            Action::Search => self.search.update(cx, |s, c| s.focus(w, c, true)),
            Action::Clear | Action::Reset => {
                self.search.update(cx, |s, c| s.set("", c));
                self.refilter(cx);
                w.focus(&self.root);
            }
            Action::Format(i) => {
                if let Some(p) = self.catalog.filtered.iter().position(|j| *j == i) {
                    self.cursor = p;
                    self.catalog.toggle(i);
                    w.focus(&self.root);
                }
            }
            Action::Common if !self.isolated => self.catalog.common(),
            Action::Revert if self.section == Section::Editor => {
                self.editor = self.original_editor.clone()
            }
            Action::Revert => self.catalog.revert(),
            Action::Windows => self.default_apps(w, cx),
            Action::Save | Action::Repair if !self.isolated => {
                match self.catalog.review(action == Action::Repair) {
                    Ok(selection) => self.review = Some(Review::Associations(selection)),
                    Err(message) => {
                        self.notice = message;
                        self.problem = true;
                    }
                }
            }
            Action::Pick if self.settings.is_some() => self.pick_editor(w, cx),
            Action::Notepad if self.settings.is_some() => self.editor.clear(),
            Action::SaveEditor if self.original_editor != self.editor => self.save_editor(w, cx),
            Action::Back => {
                self.review = None;
                self.generation = self.generation.wrapping_add(1);
                w.focus(&self.root);
            }
            Action::Apply => {
                if let Some(review) = self.review.take() {
                    self.change(review, w, cx);
                }
            }
            Action::Close if self.can_close(cx) => w.remove_window(),
            _ => {}
        }
        if self.review.is_some() {
            self.review_scroll = ScrollArea::default();
            self.generation = self.generation.wrapping_add(1);
            w.focus(&self.root);
        }
        cx.notify();
    }

    pub(super) fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let k = &event.keystroke;
        if self.review.is_none() && self.search.read(cx).focused(w) {
            return;
        }
        if event.is_held
            && !matches!(
                k.key.as_str(),
                "home" | "end" | "up" | "down" | "pageup" | "pagedown"
            )
        {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.review.is_some() && !k.modifiers.modified() && self.scroll_review(&k.key) {
            cx.stop_propagation();
            w.prevent_default();
            cx.notify();
            return;
        }
        let formats = self.section == Section::Associations;
        let n = self.catalog.filtered.len();
        let action = match k.key.as_str() {
            "tab" => {
                if k.modifiers.shift {
                    w.focus_prev()
                } else {
                    w.focus_next()
                };
                return;
            }
            "escape" if self.review.is_some() => Action::Back,
            "escape" => Action::Close,
            _ if self.review.is_some() => return,
            "f5" => Action::Refresh,
            "1" if k.modifiers.control => Action::Page(Section::Shell),
            "2" if k.modifiers.control => Action::Page(Section::Associations),
            "3" if k.modifiers.control => Action::Page(Section::Editor),
            "f" if formats && k.modifiers.control => Action::Search,
            "s" if formats && k.modifiers.control && self.catalog.dirty() > 0 => Action::Save,
            "s" if self.section == Section::Editor && k.modifiers.control => Action::SaveEditor,
            "space" | "enter" if formats && n > 0 => {
                Action::Format(self.catalog.filtered[self.cursor])
            }
            "home" | "end" | "up" | "down" | "pageup" | "pagedown" if formats && n > 0 => {
                self.cursor = match k.key.as_str() {
                    "home" => 0,
                    "end" => n - 1,
                    "up" => self.cursor.saturating_sub(1),
                    "down" => (self.cursor + 1).min(n - 1),
                    "pageup" => self.cursor.saturating_sub(7),
                    _ => (self.cursor + 7).min(n - 1),
                };
                self.list
                    .scroll_to_item(self.cursor, ScrollStrategy::Center);
                cx.stop_propagation();
                w.prevent_default();
                cx.notify();
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        w.prevent_default();
        self.act(action, w, cx);
    }
}
