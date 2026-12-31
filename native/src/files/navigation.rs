use super::*;
use qing_model::{LocalArrival, LocalDestination};
use receipt::Reveal;

#[derive(Clone)]
pub(super) enum Nav {
    Folder(String),
    LocalFolder(String),
    Archive(Box<ArchiveLocation>),
    Local,
    Back,
    Forward,
    Up,
    History(usize),
    Refresh {
        automatic: bool,
        reveal: Option<Reveal>,
    },
    Sort(Column),
    Search(String),
    More,
    Toggle(String),
    TreeMore(String),
    TreeMove(usize, Move, usize),
    Locate(usize),
}

#[derive(Clone, Copy)]
pub(super) enum Presentation {
    Location,
    Filter,
    Reveal,
    Tree(ScrollStrategy),
    Preserve,
}

impl Nav {
    fn presentation(&self) -> Presentation {
        match self {
            Self::Folder(_)
            | Self::LocalFolder(_)
            | Self::Archive(_)
            | Self::Local
            | Self::Back
            | Self::Forward
            | Self::Up
            | Self::History(_)
            | Self::Locate(_) => Presentation::Location,
            Self::Search(_) => Presentation::Filter,
            Self::Sort(_)
            | Self::Refresh {
                reveal: Some(_), ..
            } => Presentation::Reveal,
            Self::TreeMove(_, motion, _) => Presentation::Tree(keyboard::scroll_for(*motion)),
            Self::Toggle(_) | Self::TreeMore(_) => Presentation::Tree(ScrollStrategy::Top),
            Self::More | Self::Refresh { .. } => Presentation::Preserve,
        }
    }
}

struct Update {
    location: Option<Place>,
    lost: usize,
    folder_reset: bool,
    warning: Option<&'static str>,
    tree_cursor: Option<usize>,
}

impl Update {
    fn apply(&mut self, nav: Nav, epoch: &AtomicU64, seq: u64) -> Result<(), String> {
        if epoch.load(Ordering::Acquire) != seq {
            return Ok(());
        }
        let nav = match nav {
            Nav::Archive(mut archive) => {
                archive.prepare();
                self.location = Some(Place::Archive(*archive));
                return Ok(());
            }
            Nav::LocalFolder(ref path) | Nav::Folder(ref path) if self.location.is_none() => {
                self.location = Some(Place::Local(LocalBrowser::open(path)?));
                return Ok(());
            }
            Nav::Local if !matches!(self.location, Some(Place::Local(_))) => {
                self.location = Some(Place::Local(LocalBrowser::open("")?));
                return Ok(());
            }
            Nav::Local => Nav::Refresh {
                automatic: false,
                reveal: None,
            },
            other => other,
        };
        let place = self.location.as_mut().ok_or("请先选择位置。")?;
        match nav {
            Nav::Search(query) => {
                both!(place,b=>b.search_while(&query,Scope::Folder,||epoch.load(Ordering::Relaxed)==seq));
            }
            Nav::Sort(column) => {
                let descending = place.column() == column && !place.descending();
                both!(place,b=>b.sort(column,descending));
            }
            Nav::TreeMove(i, motion, rows) => {
                self.tree_cursor = match place {
                    Place::Local(b) => b.tree_move(i, motion, rows)?,
                    Place::Archive(a) => a.browser.tree_move(i, motion, rows),
                };
            }
            Nav::Toggle(path) => {
                match &mut *place {
                    Place::Local(b) => {
                        b.toggle_tree(&path)?;
                    }
                    Place::Archive(a) => {
                        a.browser.toggle_tree(&path);
                    }
                }
                self.tree_cursor = both!(place,b=>b.tree_position(&path));
            }
            other => match place {
                Place::Local(b) => match other {
                    Nav::LocalFolder(path) | Nav::Folder(path) => {
                        b.enter(&path)?;
                    }
                    Nav::Back | Nav::Forward | Nav::History(_) | Nav::Up => {
                        let destination = match other {
                            Nav::Back => LocalDestination::Back,
                            Nav::Forward => LocalDestination::Forward,
                            Nav::History(i) => LocalDestination::History(i),
                            _ => LocalDestination::Up,
                        };
                        let arrival =
                            b.revisit_while(destination, || epoch.load(Ordering::Acquire) == seq)?;
                        self.warning = match arrival {
                            LocalArrival::FolderChanged => Some("文件夹已更改，已从首页重新加载。"),
                            LocalArrival::FocusChanged => Some("原项目已更改，未恢复焦点。"),
                            _ => None,
                        };
                    }
                    Nav::Refresh { reveal, .. } => {
                        let current = || epoch.load(Ordering::Acquire) == seq;
                        (self.lost, self.folder_reset) = b.refresh_while(current)?;
                        if self.folder_reset {
                            self.warning = Some("无法确认原文件夹，已从首页重新加载。");
                        } else if let Some(reveal) = reveal {
                            match reveal {
                                Reveal::Item { entry, .. } => {
                                    self.warning = b.reveal_created_while(&entry, current).err();
                                }
                                Reveal::Published(item) => {
                                    self.warning = item.locate(b, current).err();
                                }
                                Reveal::Link(path) => {
                                    b.search("", Scope::Folder);
                                    if let Some(i) = b.position(&path) {
                                        b.select(i, false, false);
                                    }
                                }
                            }
                        }
                    }
                    Nav::More => {
                        b.load_more()?;
                    }
                    Nav::TreeMore(path) => {
                        b.tree_load_more(&path)?;
                    }
                    _ => {}
                },
                Place::Archive(a) => {
                    let b = &mut a.browser;
                    match other {
                        Nav::Folder(path) => {
                            if !b.enter(&path) {
                                return Err("包内目录已变化，请刷新。".into());
                            }
                        }
                        Nav::Back => {
                            b.back();
                        }
                        Nav::Forward => {
                            b.forward();
                        }
                        Nav::History(i) => {
                            b.go_to(i);
                        }
                        Nav::Up => {
                            b.up();
                        }
                        Nav::Locate(i) => {
                            b.locate(i);
                        }
                        _ => {}
                    }
                }
            },
        }
        Ok(())
    }
}

impl Files {
    pub(super) fn refresh(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.navigate(
            i,
            Nav::Refresh {
                automatic: false,
                reveal: None,
            },
            w,
            cx,
        );
    }

    pub(super) fn navigate(&mut self, i: usize, nav: Nav, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        if matches!(nav, Nav::Search(_)) && !self.panes[i].can_search() {
            self.panes[i].sync_inputs(cx);
            return;
        }
        if matches!(nav, Nav::Refresh { .. }) {
            if self.panes[i].location.is_none() {
                self.navigate(i, Nav::LocalFolder(String::new()), w, cx);
                return;
            }
            if let Some(a) = self.panes[i].location.as_ref().and_then(Place::archive) {
                self.list_archive(i, a.clone(), true, w, cx);
                return;
            }
        }
        if let Nav::Archive(a) = &nav
            && a.revision.is_none()
        {
            self.list_archive(i, a.as_ref().clone(), false, w, cx);
            return;
        }
        let pane = &mut self.panes[i];
        let seq = pane.next();
        pane.pending = true;
        pane.error = None;
        let epoch = pane.epoch.clone();
        let mut change = Update {
            location: if matches!(nav, Nav::Local | Nav::LocalFolder(_))
                && !matches!(pane.location, Some(Place::Local(_)))
            {
                pane.last_local.clone().map(Place::Local)
            } else {
                pane.location.clone()
            },
            lost: 0,
            folder_reset: false,
            warning: None,
            tree_cursor: pane.tree_cursor,
        };
        let presentation = nav.presentation();
        let activation = self.watch;
        let refreshed = matches!(nav, Nav::Refresh { .. });
        let automatic = matches!(
            nav,
            Nav::Refresh {
                automatic: true,
                ..
            }
        );
        self.background(
            w,
            cx,
            move || {
                let focused_path = if matches!(nav, Nav::Refresh { .. } | Nav::More) {
                    change
                        .tree_cursor
                        .and_then(|n| change.location.as_ref()?.tree_row(n))
                        .map(|row| row.path.to_owned())
                } else {
                    None
                };
                let result = change.apply(nav, &epoch, seq);
                if let Some(path) = focused_path
                    && !change.folder_reset
                {
                    change.tree_cursor = change
                        .location
                        .as_ref()
                        .and_then(|p| both!(p,b=>b.tree_position(&path)));
                }
                // A superseded projection may own the last reference to a
                // large index. Let that index drop on this worker.
                (epoch.load(Ordering::Acquire) == seq).then_some((change, result))
            },
            move |v, completed, w, cx| {
                let Some((change, result)) = completed else {
                    return;
                };
                if !v.panes[i].matches(seq) {
                    cx.background_executor()
                        .spawn(async move { drop(change) })
                        .detach();
                    return;
                }
                v.panes[i].pending = false;
                if automatic && !v.accepts_watch(activation, w) {
                    cx.background_executor()
                        .spawn(async move { drop(change) })
                        .detach();
                    return;
                }
                let pane = &mut v.panes[i];
                if let Err(error) = result {
                    if refreshed {
                        let previous = std::mem::replace(&mut pane.location, change.location);
                        cx.background_executor()
                            .spawn(async move { drop(previous) })
                            .detach();
                        pane.probe_failed = true;
                        pane.tree_cursor = None;
                        pane.origin_scroll = None;
                        pane.sync_inputs(cx);
                    }
                    pane.error = Some(if refreshed {
                        format!("刷新失败，原选择已取消。{error}")
                    } else {
                        error
                    });
                    return;
                }
                let Some(location) = change.location else {
                    return;
                };
                let presentation = if change.folder_reset {
                    pane.tree_cursor = None;
                    Presentation::Location
                } else if refreshed && change.warning.is_some() {
                    Presentation::Preserve
                } else {
                    presentation
                };
                if matches!(presentation, Presentation::Location) || (refreshed && !automatic) {
                    pane.probe_failed = false;
                }
                if matches!(presentation, Presentation::Tree(_)) || pane.tree_cursor.is_some() {
                    pane.tree_cursor = change.tree_cursor;
                }
                v.present(i, location, presentation, cx);
                if let Some(warning) = change.warning {
                    // Never replace a previous transfer receipt with a navigation warning.
                    if v.notice.is_none() {
                        v.message(warning, true, cx);
                    } else {
                        v.panes[i].error = Some(warning.into());
                    }
                }
                if change.lost > 0 {
                    // Keep the completed operation (including retained
                    // sources/partial outputs) ahead of refresh feedback.
                    v.notice.get_or_insert_default().lost[i] = change.lost;
                }
            },
        );
        cx.notify();
    }

    pub(super) fn present(
        &mut self,
        i: usize,
        location: Place,
        presentation: Presentation,
        cx: &mut Context<Self>,
    ) {
        let pane = &mut self.panes[i];
        let old = pane.location.as_ref();
        if matches!(presentation, Presentation::Location) {
            if location.archive().is_some()
                && let Some(local) = old.and_then(Place::local)
            {
                pane.last_local = Some(local.clone());
            } else if location.local().is_some()
                && let Some(previous) = pane.last_local.take()
            {
                cx.background_executor()
                    .spawn(async move { drop(previous) })
                    .detach();
            }
            pane.list_drag.set(None);
            pane.tree_drag.set(None);
            pane.origin_scroll = None;
            pane.list = Default::default();
            let same_archive = location
                .archive()
                .zip(old.and_then(Place::archive))
                .is_some_and(|(a, b)| workspace::same_directory(&a.path, &b.path));
            if !same_archive {
                pane.stale = false;
            }
            if pane.tree_cursor.is_some() {
                pane.tree_cursor = both!(&location,b=>b.tree_position(location.path()));
            }
            let path = location.path().to_owned();
            pane.path.update(cx, |f, c| f.set(path, c));
        }
        if matches!(presentation, Presentation::Filter) {
            pane.list_drag.set(None);
            if location.query().is_empty() {
                if let Some(handle) = pane.origin_scroll.take() {
                    pane.list = handle;
                } else if let Some(cursor) = location.cursor() {
                    // History restores the original focus, never a stale scroll handle.
                    pane.list.scroll_to_item(cursor, ScrollStrategy::Top);
                }
            } else {
                if old.is_some_and(|old| old.query().is_empty()) {
                    pane.origin_scroll = Some(pane.list.clone());
                }
                pane.list = Default::default();
            }
        }
        if pane.search.read(cx).value() != location.query() {
            pane.search.update(cx, |f, c| f.set(location.query(), c));
        }
        if matches!(presentation, Presentation::Reveal) && location.query().is_empty() {
            pane.origin_scroll = None;
        }
        pane.search_visible |= !location.query().is_empty();
        // A tree action or a passive refresh must never pull a manually
        // scrolled file list back to an off-screen selection. Clearing a
        // filter uses the original viewport when available.
        if pane.tree_visible {
            match presentation {
                Presentation::Location => {
                    if let Some(index) = pane
                        .tree_cursor
                        .or_else(|| both!(&location,b=>b.tree_position(location.path())))
                    {
                        pane.tree.scroll_to_item(index, ScrollStrategy::Top);
                    }
                }
                Presentation::Tree(direction) => {
                    if let Some(index) = pane.tree_cursor {
                        pane.tree.scroll_to_item(index, direction);
                    }
                }
                _ => {}
            }
        }
        if matches!(presentation, Presentation::Location | Presentation::Reveal)
            && let Some(cursor) = location.cursor()
        {
            pane.list.scroll_to_item(cursor, ScrollStrategy::Top);
        }
        let previous = pane.location.replace(location);
        // Releasing the final Arc of a large listing can cost several frames.
        if previous
            .as_ref()
            .is_some_and(|p| p.archive().is_some() || p.count() > 1000)
        {
            cx.background_executor()
                .spawn(async move { drop(previous) })
                .detach();
        }
        cx.notify();
    }

    pub(super) fn toggle_filter(
        &mut self,
        i: usize,
        show: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.panes[i].can_search() {
            return;
        }
        self.panes[i].search_visible = show;
        self.active = i;
        if show {
            let field = self.panes[i].search.clone();
            cx.defer_in(w, move |_, w, cx| {
                field.update(cx, |f, c| f.focus(w, c, true))
            });
        } else {
            self.panes[i].search.update(cx, |f, c| f.set("", c));
            self.navigate(i, Nav::Search(String::new()), w, cx);
            self.focus_pane(i, w, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Arc, ArchiveLocation, AtomicU64, Browser, Move, Nav, Notice, Place, Presentation, Scope,
        ScrollStrategy, Update,
    };

    fn archive() -> ArchiveLocation {
        let entries = ["folder/a.txt", "folder/b.txt", "third"].map(|name| qing_model::Entry {
            name: name.into(),
            size: 9,
            packed_size: 7,
            size_known: true,
            is_dir: false,
            crc: "00000000".into(),
            encrypted: false,
            modified: String::new(),
            created: String::new(),
            accessed: String::new(),
            method: String::new(),
            comment: String::new(),
            attributes: "A".into(),
        });
        ArchiveLocation {
            lease: None,
            path: r"X:\private\child.zip".into(),
            display_path: "工作台.zip / child.zip".into(),
            browser: Browser::new(Arc::new(entries.into())),
            password: None,
            codepage: None,
            revision: Some("test".into()),
            editable: true,
        }
    }

    #[test]
    fn transfer_description_uses_the_selected_member_and_logical_archive_names() {
        let mut source = archive();
        source.password = Some("not-for-display".into());
        assert!(source.browser.enter("folder/"));
        source.browser.select(0, false, false);
        let mut target = archive();
        target.display_path = "接收.zip".into();
        let proposal = super::super::transfer::Proposal {
            index: 0,
            epochs: [1, 1],
            source: Place::Archive(source),
            target: Place::Archive(target),
            action: "复制压缩包内容",
            moving: false,
            policy: "skip",
            reviewed: None,
            inputs: None,
        };
        assert_eq!(
            proposal.description(),
            [
                "来源  工作台.zip / child.zip  /  folder",
                "目标  接收.zip",
                "共 1 项，同名时跳过",
                "项目  a.txt",
            ]
        );
    }

    #[test]
    fn detached_pane_keeps_folder_and_shares_listing_without_importing_selection() {
        let mut work = archive();
        work.browser.enter("folder/");
        work.browser.select(0, false, false);
        work.browser.search("a.txt", Scope::Folder);
        let mut update = Update {
            location: None,
            lost: 0,
            folder_reset: false,
            warning: None,
            tree_cursor: None,
        };
        update
            .apply(Nav::Archive(Box::new(work.clone())), &AtomicU64::new(2), 2)
            .unwrap();
        let pane = update.location.unwrap();
        assert_eq!(pane.path(), "folder/");
        assert!(pane.address().contains("工作台.zip"));
        assert!(!pane.address().contains("private"));
        assert_eq!(pane.count(), 2);
        assert_eq!(pane.selected_count(), 0);
        assert_eq!(work.browser.query(), "a.txt");
        assert!(Arc::ptr_eq(
            pane.archive().unwrap().browser.entries(),
            work.browser.entries()
        ));
    }

    #[test]
    fn recursive_search_exposes_the_parent_and_location_restores_a_direct_selection() {
        let mut update = Update {
            location: Some(Place::Archive(archive())),
            lost: 0,
            folder_reset: false,
            warning: None,
            tree_cursor: None,
        };
        let epoch = AtomicU64::new(3);
        update
            .apply(Nav::Search("a.txt".into()), &epoch, 3)
            .unwrap();
        let place = update.location.as_ref().unwrap();
        assert_eq!(place.count(), 1);
        assert_eq!(place.match_parent(&place.item(0).unwrap()), Some("folder"));
        update.apply(Nav::Locate(0), &epoch, 3).unwrap();
        let place = update.location.unwrap();
        assert_eq!(place.path(), "folder/");
        assert_eq!(place.selected_count(), 1);
        assert!(place.query().is_empty());
        let item = place.item(place.cursor().unwrap()).unwrap();
        assert_eq!(item.name, "a.txt");
        assert!(place.match_parent(&item).is_none());
    }

    #[test]
    fn keyboard_crosses_viewport_edges_one_row_at_a_time_and_refresh_keeps_scroll() {
        for motion in [Move::Up, Move::Left, Move::PageUp, Move::Home] {
            assert!(matches!(
                Nav::TreeMove(1, motion, 7).presentation(),
                Presentation::Tree(ScrollStrategy::Top)
            ));
        }
        for motion in [Move::Down, Move::Right, Move::PageDown, Move::End] {
            assert!(matches!(
                Nav::TreeMove(1, motion, 7).presentation(),
                Presentation::Tree(ScrollStrategy::Bottom)
            ));
        }
        assert!(matches!(
            Nav::Refresh {
                automatic: true,
                reveal: None
            }
            .presentation(),
            Presentation::Preserve
        ));
        assert!(matches!(
            Nav::Refresh {
                automatic: false,
                reveal: Some(super::Reveal::Link("new".into()))
            }
            .presentation(),
            Presentation::Reveal
        ));
    }

    #[test]
    fn auto_refresh_does_not_replace_the_last_operation_receipt() {
        let mut notice = Notice {
            warning: true,
            text: "已取消操作。\n已有 2 项保留在目标文件夹。".into(),
            ..Default::default()
        };
        assert_eq!(notice.details(), notice.text);
        notice.lost[0] = 2;
        notice.lost[1] = 1;
        assert!(notice.warning);
        assert!(notice.details().starts_with(&notice.text));
        assert!(notice.details().contains("已取消选择"));
        let selection_only = Notice {
            lost: [0, 2],
            ..Default::default()
        };
        assert_eq!(selection_only.details(), selection_only.selection_note());
    }

    #[test]
    fn superseded_work_cannot_change_active_folder_or_filter() {
        let mut update = Update {
            location: Some(Place::Archive(archive())),
            lost: 0,
            folder_reset: false,
            warning: None,
            tree_cursor: None,
        };
        let epoch = AtomicU64::new(3);
        update
            .apply(Nav::Folder("folder/".into()), &epoch, 2)
            .unwrap();
        assert_eq!(update.location.as_ref().unwrap().path(), "");
        update
            .apply(Nav::Folder("folder/".into()), &epoch, 3)
            .unwrap();
        update.apply(Nav::Search("void".into()), &epoch, 1).unwrap();
        let place = update.location.as_ref().unwrap();
        assert_eq!(place.path(), "folder/");
        assert!(place.query().is_empty());
        assert_eq!(place.count(), 2);
        update.apply(Nav::Back, &epoch, 3).unwrap();
        assert_eq!(update.location.as_ref().unwrap().path(), "");
    }
}
