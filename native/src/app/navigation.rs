use super::*;
pub(super) use qing_zip::ui::reveal_row;
mod open_queue;
pub(super) use open_queue::{Choice, OpenQueue};
mod projection;
mod tab;
pub(super) use tab::Tab;
mod titles;
pub(super) use titles::parents as distinguishing_parents;
mod tree;
pub(super) use projection::Projection;
pub(super) use tree::{LocationTarget, TreeTarget};

#[derive(Clone, Copy)]
pub(super) enum TabClose {
    Ordinary,
    Cleanup,
}

/// The actual viewport includes the selection strip, DPI rounding and toolbar.
pub(super) fn page(handle: &UniformListScrollHandle, row_height: f32) -> usize {
    let viewport = f32::from(handle.0.borrow().base_handle.bounds().size.height);
    (viewport / row_height.max(1.)).floor().max(1.) as usize
}

/// Report tables render 46 logical pixels per row. In GPUI 0.2.2
/// last_item_size.item contains the padded viewport, not a row measurement.
pub(super) fn reveal_index(handle: &UniformListScrollHandle, index: usize) {
    reveal_row(handle, index, 46.);
}

/// Commands rendered for a row or menu must not follow a replaced listing,
/// another tab, or an intervening selection change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Target {
    tab: u64,
    listing: u64,
    projection: u64,
    interaction: u64,
    pending: bool,
}

impl Target {
    /// A new pointer press can arrive before GPUI repaints after a preceding
    /// selection. Row, header and selection-menu opener presses depend on
    /// the latest selection. Menu items, drags, double-clicks and UIA
    /// commands still need exact targets.
    pub(super) fn same_ready_projection(self, other: Self) -> bool {
        !self.pending
            && !other.pending
            && self.tab == other.tab
            && self.listing == other.listing
            && self.projection == other.projection
    }

    pub fn current(self, work: &Work) -> bool {
        work.browsing() && work.form.is_none() && work.tab().is_some_and(|t| t.target() == self)
    }
}

pub(super) fn numbered_notice(count: usize) -> String {
    format!("已为 {count} 个重名条目编号。此归档只读。")
}

fn manual_recycle(nested: bool, split: bool, numbered: bool) -> Result<(), &'static str> {
    if nested || split {
        return Err("请勿单独回收分卷或内层归档。");
    }
    if numbered {
        return Err("归档含重名条目，不能回收原包。请先编号解压并核对文件。");
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Nav {
    Back,
    Forward,
    Up,
    Folder(String),
    Locate(usize),
    Flat,
    Sort(Column),
    Toggle(String),
    Search(String, Scope),
    Mask(String, bool),
    SelectType(usize, bool),
}

impl Work {
    pub(super) fn receiving_archives(&self) -> bool {
        self.picking_archives
            || self.pending.opening()
            || self
                .deliveries
                .as_ref()
                .is_some_and(instance::Deliveries::pending)
    }

    // Reserve the final exit decision against a concurrent external launch.
    // No lock is held while waiting for user input or cleaning up resources.
    pub(super) fn close_inbox_if_idle(&self) -> bool {
        !self.picking_archives
            && !self.pending.opening()
            && self
                .deliveries
                .as_ref()
                .is_none_or(instance::Deliveries::close_if_idle)
    }

    // Count requests, not paths. A mixed Explorer selection opens a single
    // sheet, whereas --compress-folder opens one sheet per folder.
    pub(super) fn waiting_compressions(&self) -> usize {
        self.shell_inputs.len() + self.partial_groups.len()
    }
    pub(super) fn pending_shell(&self) -> bool {
        self.waiting_compressions() != 0
            || !self.shell_queue.is_empty()
            || !self.launch_issues.is_empty()
    }
    pub fn drain(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        if let Some(deliveries) = &self.deliveries {
            deliveries.begin_drain();
        }
        self.pending.incoming(instance::take_pending_opens());
        self.shell_inputs.extend(
            instance::take_pending_folders()
                .into_iter()
                .map(|p| vec![p]),
        );
        for group in instance::take_pending_compression_files() {
            match group {
                Ok(paths) => self.shell_inputs.push_back(paths),
                Err(e) => self.launch_issues.push_back(e),
            }
        }
        let requests = instance::take_pending_shell_extractions();
        if self.shell && self.deliveries.is_some() && !requests.is_empty() {
            let jobs = &self.jobs;
            match self.shell_queue.deliver_keep(requests, |id| {
                jobs.iter()
                    .find(|job| job.id == id)
                    .map(|job| job.path.as_str())
            }) {
                Ok(0) if self.form.is_none() => self.announce("这项解压已在队列中。", cx),
                Ok(_) => cx.notify(),
                Err(reason) => self.launch_issues.push_back(reason.into()),
            }
        } else {
            self.shell_queue.enqueue(requests);
        }
        self.partial_groups
            .extend(instance::take_pending_partial_compressions());
        self.launch_issues
            .extend(instance::take_pending_launch_issues());
        if self.shell && !self.launch_issues.is_empty() {
            self.shell_queue.prevent_auto_close();
        }
        if self.shell && self.running() == 0 && self.jobs.is_empty() && !self.pending_shell() {
            self.startup_problem(
                "未找到可处理的文件。请检查路径以及来源是否仍然存在。".into(),
                w,
                cx,
            );
            return;
        }
        self.advance(w, cx);
    }
    pub fn advance(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.form.is_some() {
            return;
        }
        if self.continue_session_close(w, cx) {
            return;
        }
        if self.shell && self.running() == 0 {
            if let Some(group) = self.partial_groups.pop_front() {
                self.review_partial(group, w, cx);
                return;
            }
            if let Some(paths) = self.shell_inputs.pop_front() {
                self.show_create(paths, w, cx);
                return;
            }
            if let Some(review) = self.shell_queue.defaults_review() {
                self.confirm_shell_defaults(review, w, cx);
                return;
            }
            if let Some(shell) = self.shell_queue.next() {
                self.shell_job(shell, w, cx);
                return;
            }
        }
        if self
            .jobs
            .iter()
            .any(|j| j.running() && j.operation == "list")
        {
            return;
        }
        while let Some((path, choice)) = self.pending.next() {
            let foreground = self.can_focus_open(Some(choice));
            if self.activate_opened(&path, foreground, w, cx) {
                continue;
            }
            if let Some(family) = qzip_core::rar_recovery_group(Path::new(&path)) {
                if foreground {
                    self.queued_recovery(path, family, w, cx);
                    return;
                }
                if self.pending.defer_recovery(path, family, choice) {
                    self.announce("有恢复卷等待核对，可在任务中继续。", cx);
                }
                continue;
            }
            let ticket = Ticket::listing(&path, None, None, true);
            self.start(
                ticket,
                Intent::Browse(jobs::Opening {
                    queued: Some(choice),
                    ..Default::default()
                }),
                w,
                cx,
            );
            return;
        }
        if let Some(reason) = self.launch_issues.pop_front() {
            if self.tabs.is_empty() && self.jobs.is_empty() {
                self.startup_problem(reason, w, cx);
            } else {
                self.launch_problem(reason, w, cx);
            }
        }
    }
    pub fn enqueue(&mut self, paths: Vec<String>, w: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let choice = self.pending.begin_resolution();
        self.enqueue_chosen(paths, choice, w, cx);
    }

    pub(super) fn enqueue_chosen(
        &mut self,
        paths: Vec<String>,
        choice: Choice,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let compact = self.shell;
        let resolve = move || -> Result<_, String> {
            let (mut paths, issues) = instance::resolve_archives(&paths)?;
            if compact && !paths.is_empty() {
                // The compact task window has no tab strip or primary
                // instance listener. Route to the regular app, which will
                // forward to an existing workbench for this profile.
                let program = std::env::current_exe().map_err(|e| e.to_string())?;
                std::process::Command::new(program)
                    .args(&paths)
                    .spawn()
                    .map_err(|e| format!("无法打开工作台。{e}"))?;
                paths.clear();
            }
            Ok((paths, issues))
        };
        self.background(
            w,
            cx,
            move || Ok(resolve()),
            move |v, result, w, cx| {
                let (paths, issues) = result.unwrap_or_else(|error| (Vec::new(), Some(error)));
                v.pending.resolved(paths, choice);
                if let Some(issue) = issues {
                    if v.pending.accepts(Some(choice)) {
                        v.launch_issues.push_back(issue);
                    } else {
                        v.notify(issue, cx);
                    }
                }
                v.advance(w, cx)
            },
        );
    }
    // Reopening a path (including handoff) moves it to the top of Recents.
    // Ordinary tab switching never reorders it or publishes a nested path.
    pub(super) fn can_focus_open(&self, choice: Option<Choice>) -> bool {
        self.pending.accepts(choice)
            && self.popup.is_none()
            && self.panel_return.is_none()
            && self.form.is_none()
            && !self.closing
    }

    fn activate_opened(
        &mut self,
        path: &str,
        foreground: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| instance::same_resolved_path(&tab.path, path))
        else {
            return false;
        };
        let id = tab.id;
        if tab.nested.is_none() {
            self.store.remember(&mut self.prefs, &tab.path);
        }
        if foreground {
            self.show_tab(id, w, cx);
        }
        true
    }
    pub fn activate(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        self.pending.chosen();
        self.show_tab(id, w, cx);
    }
    fn show_tab(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some() && self.active.is_some() {
            // A listing may complete underneath an active editor. Do not change
            // its source archive or steal its keyboard focus.
            return;
        }
        let tree = self.tree_cursor;
        if let Some(current) = self.tab_mut() {
            current.horizontal.cancel();
            if let Some(old) = current.viewport.zooming.take() {
                current.icon_size = old;
            }
            current.viewport.tree_cursor = tree;
        }
        self.scroll_drag.set(None);
        if let Some(i) = self.tabs.iter().position(|tab| tab.id == id) {
            let tab = &self.tabs[i];
            let query = tab.query().to_owned();
            let tree = tab
                .viewport
                .tree_cursor
                .filter(|&i| self.prefs.tree && i < tab.browser().tree_len());
            self.tabs_scroll.scroll_to_item(i);
            self.active = Some(id);
            self.page = Page::Archive;
            self.set_query(query, cx);
            if self.form.is_none() {
                self.focus_list(w, cx);
                self.tree_cursor = tree;
            }
        }
    }
    pub fn loaded(
        &mut self,
        path: String,
        info: jobs::Opening,
        data: Box<Loaded>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((id, epoch)) = info.refresh {
            let Some(tab) = self
                .tabs
                .iter_mut()
                .find(|t| t.matches_listing(id, epoch, &path))
            else {
                return;
            };
            let retired = tab.replace_listing(info, data);
            cx.background_executor()
                .spawn(async move { drop(retired) })
                .detach();
            self.project(id, cx);
            if self.active == Some(id)
                && let Some(filters) = &self.filters
            {
                Field::sync_result(&filters.files, "", cx);
            }
            cx.notify();
            return;
        }
        crate::launch_time::mark("listing_received");
        self.nested_loaded(&info);
        let foreground = self.can_focus_open(info.queued);
        if self.activate_opened(&path, foreground, w, cx) {
            return;
        }
        let id = self.id();
        if info.nested.is_none() {
            self.store.remember(&mut self.prefs, &path);
        }
        let conflicts = data.listing.details.conflicts.len();
        let tab = Tab::new(id, path, info, data, &self.prefs);
        let base = tab.title.base.clone();
        self.tabs.push(tab);
        titles::update(&mut self.tabs, &base);
        if foreground {
            self.show_tab(id, w, cx);
        }
        if foreground && conflicts > 0 {
            self.notify(numbered_notice(conflicts), cx);
        }
        cx.notify();
    }

    pub fn refresh(
        &mut self,
        id: u64,
        codepage: Option<u32>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_revision(id, codepage, None, w, cx);
    }

    /// Manual refresh accepts the latest version. Applying a code page
    /// must instead load the exact revision whose names were reviewed.
    pub(super) fn refresh_revision(
        &mut self,
        id: u64,
        codepage: Option<u32>,
        revision: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else {
            return;
        };
        let mut ticket = Ticket::listing(&tab.path, tab.password.clone(), codepage, false);
        ticket.request.options.reviewed_archive = revision;
        let intent = Intent::Browse(jobs::Opening {
            queued: None,
            refresh: Some((id, tab.listing_epoch)),
            password: tab.password.clone(),
            codepage,
            nested: tab.nested.clone(),
        });
        self.start(ticket, intent, w, cx);
    }

    pub(super) fn focus_tab_strip(&self, w: &mut Window) {
        if !self.tabs.is_empty()
            && self.form.is_none()
            && self.popup.is_none()
            && self.panel_return.is_none()
            && let Some(focus) = &self.tab_strip
        {
            w.focus(focus);
        }
    }
    /// Handle a close initiated on the tab strip. A workspace shortcut
    /// instead keeps the actual keyboard origin via close_requested.
    pub fn close_tab(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.iter().any(|t| t.id == id) {
            self.focus_tab_strip(w);
            self.close_requested(vec![id], false, w, cx);
        }
    }
    pub fn remove_tab(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        self.retire_tab(id, TabClose::Cleanup, w, cx);
    }

    pub(super) fn retire_tab(
        &mut self,
        id: u64,
        reason: TabClose,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let removed = self.tabs.remove(i);
        titles::update(&mut self.tabs, &removed.title.base);
        match reason {
            TabClose::Ordinary => desktop::verification::revoke_closed_tab(&removed.path),
            TabClose::Cleanup => desktop::verification::revoke_archive_verification(),
        }
        let retired = removed.retire();
        cx.background_executor()
            .spawn(async move {
                drop(retired);
            })
            .detach();
        if self.active == Some(id) {
            self.active = None;
            if self.tabs.is_empty() {
                self.page = Page::Home;
                self.focus_list(w, cx);
            } else {
                self.activate(self.tabs[i.min(self.tabs.len() - 1)].id, w, cx);
            }
        }
        cx.notify();
    }
    pub(super) fn project(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return;
        };
        let generation = tab.generation.clone();
        let seq = generation.fetch_add(1, Ordering::AcqRel) + 1;
        let mut b = tab.browser().clone();
        let request = tab.viewport.request.clone();
        let locate = request.changes_folder();
        tab.pending = true;
        let task = cx.background_executor().spawn(async move {
            let current = || generation.load(Ordering::Acquire) == seq;
            if request.apply(&mut b, current) && current() {
                Some(b)
            } else {
                None
            }
        });
        cx.spawn(async move |this, cx| {
            let data = task.await;
            let _ = this.update(cx, |v, cx| {
                let width = v.body_width();
                let Some(tab) = v.tabs.iter_mut().find(|t| t.id == id) else {
                    return;
                };
                if tab.generation.load(Ordering::Acquire) != seq {
                    return;
                }
                tab.pending = false;
                let previous = std::mem::take(&mut tab.viewport.request);
                if previous.restoring() {
                    cx.background_executor()
                        .spawn(async move { drop(previous) })
                        .detach();
                }
                if let Some(b) = data {
                    tab.accept_projection(b, width, locate);
                    if locate {
                        tab.viewport.tree_cursor = tab
                            .viewport
                            .tree_cursor
                            .and_then(|_| tab.browser().tree_position(tab.browser().folder()));
                        if v.active == Some(id) && v.tree_cursor.is_some() {
                            v.tree_cursor = tab.browser().tree_position(tab.browser().folder());
                        }
                    }
                    if v.active == Some(id)
                        && let Some(filters) = &v.filters
                    {
                        Field::sync_result(&filters.files, tab.browser().query(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn navigate(&mut self, nav: Nav, cx: &mut Context<Self>) {
        self.pending.chosen();
        self.continue_navigation(nav, cx);
    }

    pub(super) fn continue_navigation(&mut self, nav: Nav, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_mut() else { return };
        let id = tab.id;
        if tab
            .viewport
            .request
            .record(nav, &tab.data.browser, tab.pending)
        {
            self.project(id, cx);
        }
    }

    pub fn search_text(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(tab) = self.tab() {
            self.navigate(Nav::Search(text, tab.scope()), cx);
        }
    }

    pub fn clear_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.set_query("", cx);
        self.search_text(String::new(), cx);
        self.focus_list(w, cx);
    }
    pub fn move_cursor(&mut self, motion: Move, m: Modifiers, cx: &mut Context<Self>) {
        self.pending.chosen();
        let available = self.body_width();
        let row = self.t.row_height(self.prefs.density == "compact");
        let tree_cursor = self.tree_cursor;
        let Some(tab) = self.tab_mut().filter(|t| !t.pending) else {
            return;
        };
        if let Some(i) = tree_cursor {
            if let Some(node) = tab.browser().tree_row(i)
                && node.has_children
                && matches!(
                    (motion, node.expanded),
                    (Move::Left, true) | (Move::Right, false)
                )
            {
                let path = node.path.to_owned();
                reveal_row(&tab.tree_scroll, i, 30.);
                self.navigate(Nav::Toggle(path), cx);
                return;
            }
            let page_rows = page(&tab.tree_scroll, 30.);
            if let Some(p) = tab.browser_mut().tree_move(i, motion, page_rows) {
                reveal_row(&tab.tree_scroll, p, 30.);
                self.tree_cursor = Some(p);
            }
        } else {
            let columns = tab.columns(available);
            let row_height = if tab.icons { tab.icon_size as f32 } else { row };
            let count = page(&tab.scroll, row_height);
            // At a boundary, don't advance the interaction epoch (and thus
            // every UIA row ID) for a key that cannot change any state.
            // Keep revealing the cursor after a manual scroll. A plain key
            // must still collapse a range or reselect a deselected cursor.
            let browser = tab.browser();
            let stationary = browser.cursor().filter(|&at| {
                !m.shift
                    && motion.target(at, browser.len(), columns, count) == at
                    && (m.control
                        || (browser.anchor() == Some(at)
                            && browser.selection_len() == 1
                            && browser.selected(at)))
            });
            if let Some(i) = stationary.or_else(|| {
                tab.browser_mut()
                    .move_cursor(motion, columns, count, m.control, m.shift)
            }) {
                reveal_row(&tab.scroll, i / columns, row_height);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Target, dragging::Gesture, manual_recycle, numbered_notice};

    #[test]
    fn manual_recycle_requires_a_standalone_archive_without_numbered_entries() {
        for nested in [false, true] {
            for split in [false, true] {
                for numbered in [false, true] {
                    assert_eq!(
                        manual_recycle(nested, split, numbered).is_ok(),
                        !nested && !split && !numbered
                    );
                }
            }
        }
        assert_eq!(numbered_notice(2), "已为 2 个重名条目编号。此归档只读。");
    }

    #[test]
    fn a_fresh_pointer_press_can_follow_selection_only_within_the_same_projection() {
        let before = Target {
            tab: 1,
            listing: 2,
            projection: 3,
            interaction: 4,
            pending: false,
        };
        let selected = Target {
            interaction: 5,
            ..before
        };
        assert_ne!(before, selected);
        assert!(before.same_ready_projection(selected));
        let pending = Target {
            pending: true,
            ..selected
        };
        assert!(!pending.same_ready_projection(pending));
        for different in [
            Target { tab: 9, ..selected },
            Target {
                listing: 9,
                ..selected
            },
            Target {
                projection: 9,
                ..selected
            },
            pending,
        ] {
            assert!(!before.same_ready_projection(different));
            assert!(!different.same_ready_projection(before));
        }
    }

    #[test]
    fn second_press_must_hit_the_same_row_in_the_same_view_after_a_completed_click() {
        let first = Target {
            tab: 1,
            listing: 2,
            projection: 3,
            interaction: 4,
            pending: false,
        };
        let click = Gesture::Clicked {
            target: first,
            row: 7,
        };
        assert!(click.repeats(first, 7));
        assert!(!click.repeats(first, 8));
        assert!(!Gesture::Idle.repeats(first, 7));
        for changed in [
            Target { tab: 5, ..first },
            Target {
                listing: 6,
                ..first
            },
            Target {
                projection: 7,
                ..first
            },
            Target {
                interaction: 8,
                ..first
            },
            Target {
                pending: true,
                ..first
            },
        ] {
            assert!(!click.repeats(changed, 7));
        }
    }
}
