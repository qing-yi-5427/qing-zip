use super::*;

impl BatchWindow {
    fn back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.confirmation.take().is_some() {
            return;
        }
        if self.typing_path {
            self.typing_path = false;
            self.path_entry.update(cx, |f, c| f.set("", c));
            w.focus(&self.root);
        } else if self.vault.take().is_some() {
            self.scroll
                .scroll_to_item(self.selected, ScrollStrategy::Center);
            self.secret.update(cx, |f, c| f.focus(w, c, false));
        } else if self.deep_form.tab.take().is_some() {
            w.focus(&self.root);
        } else if self.secret_index.take().is_some() {
            self.secret.update(cx, |f, c| f.set("", c));
            w.focus(&self.root);
        } else if self.review.take().is_some() {
            self.scroll = UniformListScrollHandle::new();
            self.selected = 0;
            w.focus(&self.root);
        } else if self.edit.is_some_and(|e| e != Edit::New) {
            self.edit = None;
            if let Some(report) = &self.report {
                self.policy = report.policy;
            }
            self.reset_fields(w, cx);
        } else {
            self.secret.update(cx, |f, c| f.set("", c));
            w.focus(&self.root);
        }
    }

    fn confirm(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match self.confirmation.take() {
            Some(Confirmation::Discard) => {
                let Some(report) = self.report.clone() else {
                    return;
                };
                self.launch(Task::Write, w, cx, move |_, _| {
                    let mut report = Arc::unwrap_or_clone(report);
                    report.discard()?;
                    Ok(Outcome::Discarded(report))
                });
            }
            Some(Confirmation::End) => self.deep(DeepAction::End, true, w, cx),
            Some(Confirmation::Continue(skip)) => {
                let key = self.secret.read(cx).value().to_owned();
                let action = if skip {
                    DeepAction::Skip
                } else {
                    DeepAction::Continue((!key.is_empty()).then_some(key))
                };
                self.deep(action, true, w, cx);
            }
            Some(Confirmation::Close) => w.remove_window(),
            None => {}
        }
    }

    fn reveal(&mut self, recovery: bool, w: &Window, cx: &mut Context<Self>) {
        if crate::preferences::isolated() {
            self.notice = "隔离运行时不打开资源管理器。".into();
            return;
        }
        let Some(report) = &self.report else { return };
        let entry = report.entries.get(self.selected);
        let path = if let Some(group) = self.group() {
            let selected = if recovery {
                group.recovery.clone()
            } else {
                group
                    .line(self.selected)
                    .filter(|l| l.folder)
                    .map(|l| l.path.to_owned())
            };
            let Some(path) = selected else {
                return;
            };
            path
        } else if recovery {
            let Some(path) = report
                .active_deep()
                .and_then(|(i, _)| report.entries.get(i))
                .or(entry)
                .and_then(|e| e.recovery.clone())
            else {
                return;
            };
            path
        } else {
            entry
                .filter(|e| e.has_output)
                .and_then(|e| e.output.clone())
                .unwrap_or_else(|| report.destination.clone())
        };
        self.launch(Task::Dialog, w, cx, move |_, _| {
            qing_desktop::desktop::reveal_path(path)?;
            Ok(Outcome::Notice(String::new()))
        });
    }

    pub(super) fn act(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        if self.task.is_some() {
            match action {
                Action::Pause if self.can_stop_after_current() => self.control.stop(),
                Action::Cancel if self.can_cancel_current() => {
                    if let Err(error) = self.control.request_cancel() {
                        self.notice = error;
                    }
                }
                _ => return,
            }
            cx.notify();
            return;
        }
        if self.outcomes.is_some() {
            self.outcome_action(action, w, cx);
            return;
        }
        if self.vault.is_some() && !matches!(action, Action::Back | Action::Use(_)) {
            return;
        }
        if self.confirmation.is_some() && !matches!(action, Action::Back | Action::Confirm) {
            return;
        }
        if let Action::Outcomes(i) = action {
            // Reading a receipt must not clear an existing batch warning.
            if i == self.selected {
                self.open_outcomes(w);
                cx.notify();
            }
            return;
        }
        self.notice.clear();
        match action {
            Action::Mode(mode) if self.drafting() => {
                if self.mode != mode && (self.mode == Mode::Deep || mode == Mode::Deep) {
                    self.passwords.clear();
                    self.deep_form.recycle = false;
                    self.deep_form.remember_password = false;
                    self.secret.update(cx, |f, c| f.set("", c));
                }
                if self.mode != mode
                    && (self.mode == Mode::Deep
                        || mode == Mode::Deep
                        || self.policy == Policy::Overwrite)
                {
                    self.policy = self.default_policy;
                }
                self.mode = mode;
            }
            Action::Policy(policy)
                if self.edit != Some(Edit::Resume)
                    && (self.advanced() || self.mode != Mode::Deep) =>
            {
                if policy == Policy::Skip {
                    self.deep_form.recycle = false;
                }
                self.policy = policy;
            }
            Action::Settings(tab) if self.mode == Mode::Deep => {
                self.deep_form.tab = Some(tab);
                self.generation = self.generation.wrapping_add(1);
                w.focus(&self.root);
            }
            Action::Toggle(setting) if self.advanced() => self.deep_form.toggle(setting),
            Action::PickRecovery if self.advanced() && self.edit.is_some() => {
                self.launch(Task::Dialog, w, cx, |_, _| {
                    qing_desktop::try_pick_folder().map(Outcome::RecoveryFolder)
                })
            }
            Action::FocusOption(i) if self.advanced() => {
                if let Some(field) = self.deep_form.fields.get(i) {
                    field.update(cx, |f, c| f.focus(w, c, true));
                }
            }
            Action::Browse
                if self.drafting()
                    && self.preferred_mode == Mode::Deep
                    && !self.inputs.is_empty() =>
            {
                cx.set_global(BrowseRequested((*self.inputs).clone()));
                w.remove_window();
            }
            Action::Add if self.drafting() => self.launch(Task::Dialog, w, cx, |_, _| {
                qing_desktop::try_pick_files().map(Outcome::Inputs)
            }),
            Action::Paste if self.drafting() => self.paste(w, cx),
            Action::Previous if self.drafting() => {
                self.preferred_mode = self.mode;
                self.previous(w, cx);
            }
            Action::EnterPath if self.drafting() => {
                self.typing_path = true;
                self.path_entry.update(cx, |f, c| f.focus(w, c, true));
            }
            Action::FocusPath if self.typing_path => {
                self.path_entry.update(cx, |f, c| f.focus(w, c, true))
            }
            Action::AddTyped if self.typing_path => {
                let path = self
                    .path_entry
                    .read(cx)
                    .value()
                    .trim()
                    .trim_matches('"')
                    .to_owned();
                if path.is_empty() {
                    self.notice = "请先输入压缩包的完整路径。".into();
                } else {
                    self.typing_path = false;
                    self.path_entry.update(cx, |f, c| f.set("", c));
                    self.add(vec![path], cx);
                    w.focus(&self.root);
                }
            }
            Action::Pick if self.drafting() => self.launch(Task::Dialog, w, cx, |_, _| {
                qing_desktop::try_pick_folder().map(Outcome::Destination)
            }),
            Action::Remove(i) if self.drafting() => self.remove(i, cx),
            Action::Clear if self.drafting() => {
                self.inputs = Arc::new(Vec::new());
                self.passwords.clear();
                self.inputs_changed(cx);
            }
            Action::Focus(private) => {
                let field = if private {
                    &self.secret
                } else {
                    &self.destination
                };
                field.update(cx, |f, c| f.focus(w, c, true));
            }
            Action::Select(i) | Action::Review(i) => {
                if self.selected != i && self.group().is_some() {
                    self.secret.update(cx, |f, c| f.set("", c));
                    self.deep_form.remember_password = false;
                }
                self.selected = i;
                self.details_scroll = ScrollArea::default();
                if i == 0 {
                    self.scroll.scroll_to_item(i, ScrollStrategy::Top);
                }
                w.focus(&self.root);
            }
            Action::Secret(i) if self.targeted(i) && self.mode != Mode::Deep => {
                self.selected = i;
                self.secret_index = Some(i);
                let key = self.passwords.get(&i).cloned().unwrap_or_default();
                self.secret.update(cx, |f, c| {
                    f.set(key, c);
                    f.focus(w, c, true)
                });
            }
            Action::ApplySecret => {
                let Some(index) = self.secret_index.take() else {
                    return;
                };
                let key = self.secret.read(cx).value().to_owned();
                if key.is_empty() {
                    self.passwords.remove(&index);
                } else {
                    self.passwords.insert(index, key);
                }
                self.secret.update(cx, |f, c| f.set("", c));
                w.focus(&self.root);
            }
            Action::Vault => self.launch(Task::Dialog, w, cx, |_, _| {
                let entries = qing_desktop::password_book::password_book_list()?;
                Ok(Outcome::Vault(picker::Picker::new(
                    entries.into_iter().map(|e| (e.id, e.label)),
                )))
            }),
            Action::Use(i) => {
                let Some(id) = self.vault.as_ref().and_then(|v| v.id(i)).map(str::to_owned) else {
                    return;
                };
                self.launch(Task::Dialog, w, cx, move |_, _| {
                    qing_desktop::password_book::password_book_get(id).map(Outcome::Password)
                });
            }
            Action::Start
                if !self.advanced()
                    && !self.typing_path
                    && self.review.is_none()
                    && self.secret_index.is_none()
                    && self.vault.is_none() =>
            {
                if self.blocked && self.mode != Mode::Test {
                    self.notice = "请先处理无法读取的续跑记录。".into();
                } else {
                    self.prepare(w, cx);
                }
            }
            Action::Approve => {
                if let Some(review) = self.review.take() {
                    self.scroll = UniformListScrollHandle::new();
                    self.run(review, true, w, cx);
                }
            }
            Action::Back => self.back(w, cx),
            Action::Edit(edit) => self.edit_report(edit, w, cx),
            Action::Reload
                if !self
                    .report
                    .as_ref()
                    .is_some_and(|r| r.active_deep().is_some()) =>
            {
                self.reload(w, cx)
            }
            Action::Backup if self.damaged => self.launch(Task::Write, w, cx, |_, _| {
                super::super::backup_damaged()
                    .map(|path| Outcome::Backup(path.display().to_string()))
            }),
            Action::Open(recovery) => self.reveal(recovery, w, cx),
            Action::Discard => self.confirmation = Some(Confirmation::Discard),
            Action::Confirm => self.confirm(w, cx),
            Action::DeepContinue => {
                let key = self.secret.read(cx).value().to_string();
                self.deep(
                    DeepAction::Continue((!key.is_empty()).then_some(key)),
                    false,
                    w,
                    cx,
                );
            }
            Action::DeepSkip => self.deep(DeepAction::Skip, false, w, cx),
            Action::DeepEnd => self.confirmation = Some(Confirmation::End),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.path_entry.read(cx).focused(w)
            || self.destination.read(cx).focused(w)
            || self.secret.read(cx).focused(w)
            || self.deep_form.fields.iter().any(|f| f.read(cx).focused(w))
        {
            return;
        }
        let k = &event.keystroke;
        if event.is_held
            && !matches!(
                k.key.as_str(),
                "home" | "end" | "up" | "down" | "pageup" | "pagedown"
            )
        {
            // A repeated key may now target the confirmation that just opened.
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if let Some(view) = self.outcomes.as_ref()
            && k.key != "tab"
        {
            let action = if k.key == "escape" {
                Some(Action::Back)
            } else {
                view.navigation(k.key.as_str())
            };
            if let Some(action) = action {
                cx.stop_propagation();
                w.prevent_default();
                self.act(action, w, cx);
            }
            return;
        }
        let n = if self.advanced() { 0 } else { self.len() };
        let action = match k.key.as_str() {
            "tab" => {
                if k.modifiers.shift {
                    w.focus_prev()
                } else {
                    w.focus_next()
                };
                return;
            }
            "escape" => Action::Back,
            "o" if k.modifiers.control => Action::Add,
            "l" if k.modifiers.control => Action::EnterPath,
            "1" if k.modifiers.control => Action::Mode(Mode::Test),
            "2" if k.modifiers.control => Action::Mode(Mode::Extract),
            "3" if k.modifiers.control => Action::Mode(Mode::Smart),
            "4" if k.modifiers.control => Action::Mode(Mode::Deep),
            "v" if k.modifiers.control => Action::Paste,
            "enter" if k.modifiers.control => Action::Start,
            "enter" if self.vault.is_some() => {
                let Some(i) = self.vault.as_ref().and_then(|v| v.selected()) else {
                    cx.stop_propagation();
                    w.prevent_default();
                    self.notice = "请先选择一条密码。".into();
                    cx.notify();
                    return;
                };
                Action::Use(i)
            }
            "enter" if !k.modifiers.modified() && self.outcome_count() > 0 => {
                Action::Outcomes(self.selected)
            }
            "delete" if self.drafting() => Action::Remove(self.selected),
            "home" | "end" | "up" | "down" | "pageup" | "pagedown" if n > 0 => {
                if let Some(vault) = self.vault.as_mut() {
                    if self.task.is_none()
                        && let Some(i) = vault.navigate(k.key.as_str())
                    {
                        self.notice.clear();
                        self.scroll.scroll_to_item(i, ScrollStrategy::Center);
                        w.focus(&self.root);
                        cx.notify();
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                    return;
                }
                let Some(target) = picker::target(Some(self.selected), n, k.key.as_str()) else {
                    return;
                };
                self.scroll.scroll_to_item(target, ScrollStrategy::Center);
                Action::Select(target)
            }
            _ => return,
        };
        cx.stop_propagation();
        w.prevent_default();
        self.act(action, w, cx)
    }
}
