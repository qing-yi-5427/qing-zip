use super::*;

// AccessKit hashes the Debug form of actions. Keep private values, paths,
// inventories, credentials and operation requests out of this enum.
#[derive(Clone, Copy, Debug)]
pub(super) enum Action {
    Pane(usize, PaneCmd),
    Menu(Menu),
    Transfer(bool),
    Conflict(&'static str),
    Preserve,
    Details,
    HideNotice,
    LocateOutput(u64),
    Cancel(u64),
    Dismiss,
    Form(FormCmd),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PaneCmd {
    Back,
    Forward,
    Parent,
    LeaveArchive(u64),
    History(usize),
    Refresh,
    Tree,
    Find,
    CloseSearch,
    FocusSearch,
    Address,
    Root,
    Local,
    ChooseFolder,
    ChooseArchive,
    Initial,
    Credentials,
    AutoRefresh,
    Toggle(usize),
    Activate(usize),
    OpenArchive(usize),
    Locate(usize),
    All,
    Invert,
    Sort(Column),
    More(u64),
    TreeOpen(usize),
    TreeToggle(usize),
    TreeMore(usize, u64),
    New(bool),
    CreateLink,
    Inspect(usize),
    Streams,
    Error,
    Stop,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum FormCmd {
    Submit,
    Confirm,
    Technical,
    Focus(usize),
    Pick(usize),
    Encoding(&'static str),
    LinkKind(LinkKind),
    Clear(bool),
    LoadDraft,
    Reload,
    Stream(StreamCmd),
}

// A request is bound to the snapshot that supplied its page cursor.
// Keep paths and serialized cursors out of UI Automation command identities.
fn page_command(epoch: u64, list_more: bool, tree: Option<(usize, bool)>) -> Option<PaneCmd> {
    match tree {
        Some((row, true)) => Some(PaneCmd::TreeMore(row, epoch)),
        Some((_, false)) => None,
        None => list_more.then_some(PaneCmd::More(epoch)),
    }
}

// Never expose the working directory of a nested archive. The saved
// local browser, when present, also preserves its own history and filter.
fn local_return(saved: bool, nested: bool, path: &str) -> Nav {
    if saved || nested {
        Nav::Local
    } else {
        Nav::LocalFolder(parent(path))
    }
}

impl Pane {
    pub(super) fn parent_command(&self) -> PaneCmd {
        if self
            .location
            .as_ref()
            .and_then(Place::archive)
            .is_some_and(|a| a.browser.folder().is_empty())
        {
            PaneCmd::LeaveArchive(self.epoch.load(Ordering::Acquire))
        } else {
            PaneCmd::Parent
        }
    }

    pub(super) fn more_command(&self, tree: Option<usize>) -> Option<PaneCmd> {
        let view = self.ready().ok()?.local()?;
        let tree = tree.map(|row| {
            let more = self.tree_visible
                && view
                    .tree_row(row)
                    .is_some_and(|node| node.expanded && view.tree_has_more(node.path));
            (row, more)
        });
        page_command(self.epoch.load(Ordering::Acquire), view.has_more(), tree)
    }

    pub(super) fn focused_more(&self) -> Option<PaneCmd> {
        self.more_command(self.tree_cursor.filter(|_| self.tree_visible))
    }
}

impl Action {
    pub(super) fn focus_action(self) -> bool {
        matches!(
            self,
            Self::Pane(_, PaneCmd::FocusSearch | PaneCmd::Address) | Self::Form(FormCmd::Focus(_))
        )
    }
}

impl Files {
    pub(super) fn output_here(&self) -> Option<(u64, &Arc<receipt::Published>)> {
        let (id, item) = self.notice.as_ref()?.output.as_ref()?;
        let pane = self.panes.get(item.pane)?;
        let folder = pane.location.as_ref()?.local()?;
        (!pane.pending && item.in_folder(folder.path())).then_some((*id, item))
    }

    pub(super) fn act(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if let Action::Cancel(id) = action {
            if self.running.as_ref().is_some_and(|job| job.id == id) {
                self.cancel(cx);
            }
            return;
        }
        if self.busy() {
            return;
        }
        if self.form.is_some() {
            match action {
                Action::Dismiss => self.dismiss(w, cx),
                Action::Form(command) => self.form_command(command, w, cx),
                _ => {}
            }
            return;
        }
        match action {
            Action::Menu(menu) => self.popup(menu, w.mouse_position(), w, cx),
            Action::Pane(i, cmd) => self.pane_command(i, cmd, w, cx),
            Action::Transfer(moving) => self.transfer(moving, false, w, cx),
            Action::Conflict(policy) => self.overwrite = policy,
            Action::Preserve => preferences::set_add_preserve(!preferences::add_preserve(cx), cx),
            Action::Details => {
                if let Some(notice) = &self.notice {
                    self.show(Sheet::Details(notice.details()), vec![], w, cx);
                }
            }
            Action::HideNotice => self.notice = None,
            Action::LocateOutput(requested) => {
                if let Some((id, item)) = self.output_here()
                    && id == requested
                {
                    let i = item.pane;
                    let reveal = Some(receipt::Reveal::Published(item.clone()));
                    self.focus_pane(i, w, cx);
                    self.navigate(
                        i,
                        Nav::Refresh {
                            automatic: false,
                            reveal,
                        },
                        w,
                        cx,
                    );
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn pane_command(&mut self, i: usize, cmd: PaneCmd, w: &mut Window, cx: &mut Context<Self>) {
        use PaneCmd::*;
        if i >= self.panes.len() {
            return;
        }
        match cmd {
            Parent | LeaveArchive(_) if self.panes[i].parent_command() != cmd => return,
            More(_) if self.panes[i].more_command(None) != Some(cmd) => return,
            TreeMore(row, _) if self.panes[i].more_command(Some(row)) != Some(cmd) => return,
            _ => {}
        }
        if self.panes[i].pending
            && !matches!(
                cmd,
                Stop | Find
                    | CloseSearch
                    | FocusSearch
                    | Address
                    | Root
                    | Local
                    | ChooseArchive
                    | ChooseFolder
                    | Initial
            )
        {
            return;
        }
        self.focus_pane(i, w, cx);
        let pane = &self.panes[i];
        let place = pane.location.as_ref();
        let nav = match cmd {
            Back => Nav::Back,
            Forward => Nav::Forward,
            Parent => Nav::Up,
            History(n) => Nav::History(n),
            Root => Nav::LocalFolder(String::new()),
            Local | LeaveArchive(_) => {
                let Some(a) = place.and_then(Place::archive) else {
                    return;
                };
                local_return(
                    pane.last_local.is_some(),
                    a.lease.is_some() || a.display_path != a.path,
                    &a.path,
                )
            }
            Sort(c) => Nav::Sort(c),
            More(_) => Nav::More,
            Locate(row) => Nav::Locate(row),
            Refresh => return self.refresh(i, w, cx),
            Stop => {
                let pane = &mut self.panes[i];
                pane.next();
                pane.pending = false;
                // The old selection is actionable again. Its actual path and
                // filter must agree with the inputs before enabling commands.
                pane.sync_inputs(cx);
                return;
            }
            Initial => match self.initial.clone() {
                Some(a) => Nav::Archive(Box::new(a)),
                None => return self.error("请先在工作台打开压缩包。", cx),
            },
            Tree => {
                let pane = &mut self.panes[i];
                pane.tree_visible = !pane.tree_visible;
                if pane.tree_visible {
                    pane.tree_cursor = pane
                        .location
                        .as_ref()
                        .and_then(|p| both!(p,b=>b.tree_position(p.path())))
                        .or(Some(0));
                    if let Some(at) = pane.tree_cursor {
                        pane.tree.scroll_to_item(at, ScrollStrategy::Top);
                    }
                }
                return;
            }
            TreeOpen(row) | TreeToggle(row) | TreeMore(row, _) => {
                let Some(node) = place.and_then(|p| p.tree_row(row)) else {
                    return;
                };
                let path = node.path.to_owned();
                self.panes[i].tree_cursor = Some(row);
                match cmd {
                    TreeOpen(_) => Nav::Folder(path),
                    TreeMore(_, _) => Nav::TreeMore(path),
                    _ => Nav::Toggle(path),
                }
            }
            Address => {
                if place.and_then(Place::archive).is_some() {
                    self.popup(Menu::History(i), w.mouse_position(), w, cx);
                } else {
                    pane.path.update(cx, |field, c| field.focus(w, c, true));
                }
                return;
            }
            Find => return self.toggle_filter(i, !pane.search_visible, w, cx),
            FocusSearch => return self.toggle_filter(i, true, w, cx),
            CloseSearch => return self.toggle_filter(i, false, w, cx),
            ChooseArchive => return self.choose(Some(i), None, true, w, cx),
            ChooseFolder => return self.choose(Some(i), None, false, w, cx),
            Credentials => {
                if let Some(a) = place.and_then(Place::archive) {
                    self.credentials(i, a.clone(), true, w, cx);
                }
                return;
            }
            AutoRefresh => {
                let pane = &mut self.panes[i];
                pane.auto_refresh = !pane.auto_refresh;
                pane.probe_failed = false;
                if pane.auto_refresh {
                    self.refresh(i, w, cx);
                }
                return;
            }
            Toggle(n) | Activate(n) => {
                return self.row_click(
                    i,
                    n,
                    Modifiers {
                        control: matches!(cmd, Toggle(_)),
                        ..Default::default()
                    },
                    matches!(cmd, Activate(_)),
                    w,
                    cx,
                );
            }
            OpenArchive(n) => {
                if let Some(row) = place
                    .filter(|p| p.local().is_some())
                    .and_then(|p| p.item(n))
                    .filter(|r| !r.directory && !r.linked)
                {
                    self.open_file(i, row.path.to_owned(), w, cx);
                }
                return;
            }
            All | Invert => {
                let Some(place) = &mut self.panes[i].location else {
                    return;
                };
                let clear = place.selected_count() > 0 && !matches!(cmd, Invert);
                both!(place,b=>if matches!(cmd,Invert) {b.invert_selection()} else if clear {b.clear_selection()} else {b.select_all()});
                return;
            }
            New(directory) => return self.create(i, directory, w, cx),
            CreateLink => return self.new_link(i, w, cx),
            Inspect(n) => {
                if let Some(row) = place
                    .filter(|p| p.local().is_some())
                    .and_then(|p| p.item(n))
                    .filter(|r| r.linked)
                {
                    self.inspect(row.path.to_owned(), w, cx);
                }
                return;
            }
            Streams => return self.streams(i, w, cx),
            Error => {
                if let Some(error) = &pane.error {
                    self.show(Sheet::Details(error.clone()), vec![], w, cx);
                }
                return;
            }
        };
        self.navigate(i, nav, w, cx);
    }

    pub(super) fn row_click(
        &mut self,
        i: usize,
        n: usize,
        modifiers: Modifiers,
        open: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() || self.form.is_some() || self.menu.is_some() || self.panes[i].pending {
            return;
        }
        self.focus_pane(i, w, cx);
        let Some(place) = &mut self.panes[i].location else {
            return;
        };
        let Some(item) = place.item(n) else {
            return;
        };
        if item.linked {
            return;
        }
        if open {
            let path = item.path.to_owned();
            if item.directory {
                self.navigate(i, Nav::Folder(path), w, cx);
                return;
            }
            if place.match_parent(&item).is_some() {
                self.navigate(i, Nav::Locate(n), w, cx);
                return;
            }
            // Never hand an arbitrary local executable to the shell.
            if place.local().is_some() && qing_desktop::associations::has_archive_suffix(&path) {
                self.open_file(i, path, w, cx);
                return;
            }
        }
        both!(place,b=>b.select(n,modifiers.control,modifiers.shift));
        cx.notify();
    }

    fn open_file(&mut self, i: usize, path: String, w: &mut Window, cx: &mut Context<Self>) {
        let next = ArchiveLocation {
            lease: None,
            display_path: path.clone(),
            path,
            password: None,
            codepage: None,
            revision: None,
            browser: Browser::new(Arc::new(vec![])),
            editable: false,
        };
        self.list_archive(i, next, false, w, cx);
    }

    pub(super) fn choose(
        &mut self,
        i: Option<usize>,
        field: Option<usize>,
        archive: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = i
            .and_then(|i| {
                self.panes[i]
                    .location
                    .as_ref()
                    .and_then(Place::local)
                    .map(|b| b.path().to_owned())
            })
            .or_else(|| {
                field.and_then(|n| {
                    self.form
                        .as_ref()?
                        .fields
                        .get(n)
                        .map(|f| f.read(cx).value().to_owned())
                })
            });
        self.choosing = true;
        self.background(
            w,
            cx,
            move || qing_desktop::try_pick_location(from, archive),
            move |v, file, w, cx| {
                v.choosing = false;
                crate::ui::restore(w, cx);
                let path = match file {
                    Ok(Some(path)) => path,
                    Ok(None) => return,
                    Err(error) => return v.error(error, cx),
                };
                if let Some(i) = i {
                    if archive {
                        v.open_file(i, path, w, cx);
                    } else {
                        v.navigate(i, Nav::LocalFolder(path), w, cx);
                    }
                } else if let Some(n) = field
                    && let Some(form) = &mut v.form
                    && let Some(field) = form.fields.get(n)
                {
                    field.update(cx, |f, c| f.set(&path, c));
                    form.error.clear();
                }
            },
        );
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Nav, PaneCmd, local_return, page_command};

    #[test]
    fn archive_exit_prefers_saved_history_and_never_opens_a_nested_work_directory() {
        let path = "documents/example.zip";
        assert!(
            matches!(local_return(false, false, path), Nav::LocalFolder(p) if p == "documents")
        );
        for (saved, nested) in [(true, false), (true, true), (false, true)] {
            assert!(matches!(local_return(saved, nested, path), Nav::Local));
        }
    }

    #[test]
    fn paging_never_switches_the_requested_tree_node_to_a_list_or_newer_location() {
        let list = page_command(4, true, None);
        assert_eq!(list, Some(PaneCmd::More(4)));
        assert_ne!(list, page_command(5, true, None));
        assert_eq!(page_command(4, false, None), None);
        assert_eq!(page_command(4, true, Some((2, false))), None);
        let tree = page_command(4, true, Some((2, true)));
        assert_eq!(tree, Some(PaneCmd::TreeMore(2, 4)));
        assert_eq!(tree, page_command(4, false, Some((2, true))));
        assert_ne!(tree, page_command(4, true, Some((3, true))));
        assert_ne!(tree, page_command(5, true, Some((2, true))));
    }
}
