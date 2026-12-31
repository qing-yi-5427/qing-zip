use super::*;
mod picker;
mod shortcuts;

impl Work {
    /// Enter or Down from a search field moves the keyboard cursor. Keep the
    /// user's range selection and anchor, and never focus a stale projection.
    pub(super) fn focus_search_result(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.browsing() || self.form.is_some() || self.popup.is_some() {
            return;
        }
        let query = self.query(cx);
        if !query.is_empty() {
            let Some(tab) = self
                .tab_mut()
                .filter(|t| !t.pending && t.browser().query() == query)
            else {
                return;
            };
            if !tab.browser_mut().focus(0) {
                return;
            }
            navigation::reveal_index(&tab.scroll, 0);
        }
        self.focus_list(w, cx);
    }

    pub(super) fn act(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.writing() {
            return;
        }
        // A later gesture supersedes even an explicit request to cancel.
        self.cancelled_review = None;
        let a = match a {
            Action::MenuItem(id, index) => match self.menu_command(id, index, cx) {
                Some(action) => action,
                None => return,
            },
            Action::MenuBack(id) => {
                self.menu_back(id, w, cx);
                return;
            }
            Action::SortHeader(header) => match header.resolve(self) {
                Some(nav) => Action::Navigate(nav),
                None => return,
            },
            other => other,
        };
        if let Some(menu) = self.popup.take() {
            if menu.from_tabs && matches!(a, Action::Hide | Action::CloseAll | Action::CloseOthers)
            {
                self.focus_tab_strip(w);
            } else if matches!(a, Action::Hide | Action::Choice(..)) {
                menu.restore_focus(self, w);
            }
            if a == Action::Hide {
                cx.notify();
                return;
            }
        }
        if !matches!(a, Action::TaskPanel | Action::Hide) {
            self.panel_return = None;
        }
        if let Err(e) = self.execute(a, w, cx) {
            self.error(e, cx);
        }
        cx.notify();
    }
    fn execute(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        use Action as A;
        match a {
            A::InView(target, command) => {
                if target.current(self) {
                    return self.execute(*command, w, cx);
                }
                return Ok(());
            }
            A::MenuItem(_, _) | A::MenuBack(_) | A::SortHeader(_) => return Ok(()),
            A::Submit => return self.submit(w, cx),
            A::Dismiss => self.dismiss(w, cx),
            A::Hide => {
                self.popup = None;
                if let Some(saved) = self.panel_return.take() {
                    self.ax.restore_focus(0, &saved, w);
                } else {
                    w.focus(&self.root);
                }
            }
            A::Menu(menu) => self.button_menu(menu, w, cx),
            A::Choose(id) => self.button_menu(Menu::Choice(id), w, cx),
            A::Pick(id) => self.pick(id, w, cx)?,
            A::Choice(id, value) => self.change_option(id, Some(value), w, cx)?,
            A::Toggle(id) => self.change_option(id, None, w, cx)?,
            A::Focus(id) => self.field_focus(id, w, cx),
            A::Remove(i) => self.remove_source(i, w, cx),
            A::Alias(i) => self.alias(i, w, cx),
            A::SelectSource(id, i) => self.select_source(id, i, Modifiers::default(), w, cx),
            A::ToggleSource(id, i) => self.select_source(
                id,
                i,
                Modifiers {
                    control: true,
                    ..Default::default()
                },
                w,
                cx,
            ),
            A::Algorithm(pick) => self.algorithm(pick, w, cx),
            A::Inspect(i) => self.inspect_row(i, cx),
            A::MarkRecovery(id, i) => self.mark_recovery(id, i, cx)?,
            A::Dialog(id) => self.dialog_action(id, w, cx)?,
            A::Exit => {
                if self.request_close(w, cx) {
                    w.remove_window();
                }
            }
            A::Page(page) => {
                self.pending.chosen();
                qing_zip::batch::window::HistoryProbe::visit(page == Page::Jobs, cx);
                self.page = page;
                self.focus_list(w, cx);
            }
            A::Open => self.choose_archives(false, w, cx),
            A::SmartOpen => self.choose_archives(true, w, cx),
            A::OpenPath | A::ClearRecent | A::Mask(_) => self.begin_simple(a, w, cx),
            A::Create => self.show_create(vec![], w, cx),
            A::OpenRecent(target) => {
                if let Some(path) = target.path(self) {
                    self.enqueue(vec![path.to_owned()], w, cx);
                }
            }
            A::ForgetRecent(target) => {
                if let Some(path) = target.path(self).map(str::to_owned) {
                    self.store.forget(&mut self.prefs, &path);
                }
            }
            A::Tab(id) => self.activate(id, w, cx),
            A::CloseTab(id) => self.close_tab(id, w, cx),
            A::CloseCurrent => {
                if let Some(id) = self.active {
                    self.close_requested(vec![id], false, w, cx);
                }
            }
            A::CloseOthers | A::CloseAll => {
                let ids = self
                    .tabs
                    .iter()
                    .rev()
                    .filter(|tab| a == A::CloseAll || Some(tab.id) != self.active)
                    .map(|t| t.id)
                    .collect::<Vec<_>>();
                if a == A::CloseOthers {
                    self.close_others(ids, w, cx);
                } else {
                    self.close_requested(ids, false, w, cx);
                }
            }
            A::Visit(target, nav) => {
                if target.current(self) {
                    self.execute(A::Navigate(nav), w, cx)?;
                }
            }
            A::Navigate(nav) => {
                self.focus_list(w, cx);
                self.navigate(nav, cx);
            }
            A::Refresh => {
                if let Some(tab) = self.tab() {
                    self.refresh(tab.id, tab.codepage, w, cx);
                }
            }
            A::Find => {
                self.pending.chosen();
                let Some(filters) = &self.filters else {
                    return Ok(());
                };
                let field = if self.browsing() {
                    &filters.files
                } else {
                    self.page = Page::Tools;
                    &filters.tools
                };
                field.update(cx, |f, c| f.focus(w, c, true));
            }
            A::Clear => {
                if self.page == Page::Tools {
                    if let Some(filters) = &self.filters {
                        filters.tools.update(cx, |f, c| {
                            f.set("", c);
                            f.focus(w, c, false);
                        });
                    }
                } else if self.filters.is_some() {
                    self.clear_search(w, cx);
                }
            }
            A::Scope => {
                if let Some(tab) = self.tab() {
                    let scope = if tab.scope() == Scope::Archive {
                        Scope::Folder
                    } else {
                        Scope::Archive
                    };
                    self.navigate(Nav::Search(self.query(cx).to_owned(), scope), cx);
                }
            }
            A::SelectType(on) => {
                let Some(tab) = self.tab().filter(|t| !t.pending) else {
                    return Ok(());
                };
                let Some(at) = tab.browser().cursor() else {
                    return Ok(());
                };
                self.focus_list(w, cx);
                self.navigate(Nav::SelectType(at, on), cx);
            }
            A::ToggleSelection(target, _) | A::Select(target, _) if !target.current(self) => {
                return Ok(());
            }
            A::SelectAll
            | A::ClearSelection
            | A::Invert
            | A::Select(_, _)
            | A::ToggleSelection(_, _) => {
                let Some(tab) = self.tab_mut().filter(|t| !t.pending) else {
                    return Ok(());
                };
                let b = tab.browser_mut();
                match a {
                    A::SelectAll => b.select_all(),
                    A::ClearSelection => b.clear_selection(),
                    A::Invert => b.invert_selection(),
                    A::Select(_, i) => b.select(i, false, false),
                    A::ToggleSelection(_, i) => b.select(i, true, false),
                    _ => {}
                }
                self.pending.chosen();
                self.focus_list(w, cx);
            }
            A::TreeRow(target) | A::TreeToggle(target) => {
                let toggle = matches!(a, A::TreeToggle(_));
                if let Some(nav) = target.navigation(self, toggle) {
                    self.focus_list(w, cx);
                    self.tree_cursor = Some(target.row);
                    self.navigate(nav, cx);
                }
            }
            A::List(icons) => {
                if let Some(tab) = self.tab_mut() {
                    tab.icons = icons;
                    self.prefs.list_style = if icons { "icons" } else { "details" }.into();
                    self.save();
                }
            }
            A::ZoomIcons(delta) => {
                if let Some(tab) = self.tab_mut() {
                    let next = tab.icon_size.saturating_add_signed(delta).clamp(80, 256);
                    if tab.icons && tab.icon_size == next {
                        return Ok(());
                    }
                    tab.icons = true;
                    tab.icon_size = next;
                    self.prefs.icon_size = next;
                    self.prefs.list_style = "icons".into();
                    self.save();
                }
            }
            A::Theme(scheme) => {
                self.prefs.theme = scheme;
                publish_appearance(&self.prefs, cx);
                self.save();
            }
            A::Tree => {
                self.tree_cursor = None;
                self.preference("tree", cx)
            }
            A::Status => self.preference("status", cx),
            A::Toolbar(value) => self.set_preference("toolbar", value, cx),
            A::Pref(name) => self.preference(name, cx),
            A::Set(name, value) => self.set_preference(name, value, cx),
            A::Columns => self.columns(w, cx),
            A::TaskPanel => {
                if let Some(saved) = self.panel_return.take() {
                    self.ax.restore_focus(0, &saved, w);
                } else {
                    // Preserve the current control's identity even while the
                    // covered page's tab stops are absent from the tree.
                    self.panel_return = Some(self.ax.save_focus_or(w, cx, &self.root));
                    w.focus(&self.root);
                    self.pending.chosen();
                }
            }
            A::Task(id) => self.job_details(id, w, cx),
            A::Shell(command) => self.queue_action(command, w, cx),
            A::NextCompression(last) => {
                if self.shell
                    && self.waiting_compressions() > 0
                    && self
                        .recent_job()
                        .is_some_and(|j| j.id == last && j.operation == "create" && !j.running())
                {
                    self.advance(w, cx);
                }
            }
            A::CompressionReceipts => self.compression_receipts(w, cx),
            A::Cancel(id) => {
                if let Some(j) = self.job(id)
                    && j.running()
                    && j.cancel_wait().is_none()
                {
                    j.cancel()?;
                    self.cancelled_review = jobs::CancelledReview::capture(self, id);
                    self.shell_queue.cancel_requested(id);
                }
            }
            A::ClearJobs => self.jobs.retain(Job::retained),
            A::ShowOutput(id) => {
                if let Some(job) = self.job(id).filter(|j| !j.output.is_empty()) {
                    self.reveal(job.output.clone(), w, cx);
                }
            }
            A::Extract | A::Standard | A::Deep | A::Quick(_) | A::ExtractRecycle => {
                self.extract(a, w, cx)?
            }
            A::Test => {
                let tab = self.tab().ok_or("请先打开压缩包。")?;
                let mut req = request("test", &tab.path);
                req.options = tab.review()?;
                self.start(Ticket::from(req), Intent::Normal, w, cx);
            }
            A::Reveal => {
                if let Some(tab) = self.tab() {
                    self.reveal(tab.archive_location()?.outer, w, cx);
                }
            }
            A::Tool("queued-recovery") => {
                if self.form.is_none()
                    && let Some((path, family)) = self.pending.resume_recovery()
                {
                    self.queued_recovery(path, family, w, cx);
                }
            }
            A::Tool("archive-preview") => self.preview_images(w, cx)?,
            A::Tool(tool) => self.tool(tool, w, cx)?,
            A::CheckUpdate => self.tool("updates", w, cx)?,
            A::Help => self.tool("help", w, cx)?,
            A::About => self.tool("about", w, cx)?,
            A::Sessions => self.sessions(w, cx),
            A::Copies => self.tool("copies", w, cx)?,
            A::Enter | A::Preview | A::Nested | A::EditExternal => {
                self.open_member(a, None, w, cx)?
            }
            A::Codepage
            | A::Properties
            | A::SelectedInfo
            | A::Comment
            | A::SaveNested
            | A::Add
            | A::Delete
            | A::Rename
            | A::CopyPath
            | A::CopyMemberPath
            | A::CopyArchivePath
            | A::CopyFiles
            | A::SaveAs
            | A::Recycle => self.maintenance(a, w, cx)?,
        }
        Ok(())
    }
    pub(crate) fn reveal(&mut self, path: String, w: &mut Window, cx: &mut Context<Self>) {
        let owner = self.form.as_ref().map(|f| f.id);
        self.background(
            w,
            cx,
            move || desktop::desktop::reveal_path(path),
            move |v, target, _, cx| {
                use desktop::desktop::RevealTarget;
                if !isolated() || owner != v.form.as_ref().map(|f| f.id) {
                    return;
                }
                let message = match target {
                    RevealTarget::File => "已核对文件位置（隔离模式）",
                    RevealTarget::Folder => "已核对文件夹位置（隔离模式）",
                };
                if owner.is_some() {
                    v.announce_form(message, cx);
                } else {
                    v.announce(message, cx);
                }
            },
        );
    }
    pub(crate) fn forget_recycled(&mut self, path: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.store.forget_resolved(&mut self.prefs, path);
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|t| instance::same_resolved_path(&t.path, path))
        {
            self.remove_tab(tab.id, w, cx);
        }
    }
    pub(crate) fn dropped(&mut self, paths: Vec<String>, w: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.writing() || self.drag.active() || paths.is_empty() {
            return;
        }
        self.popup = None;
        self.panel_return = None;
        let result = if self.form.is_some() {
            self.drop_on_form(paths, w, cx)
        } else if self.browsing() {
            self.drop_on_archive(paths, w, cx);
            Ok(())
        } else {
            self.intake(paths, w, cx);
            Ok(())
        };
        if let Err(e) = result {
            self.error(e, cx);
        }
    }
}
