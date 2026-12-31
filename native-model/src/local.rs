use crate::{
    history::History,
    listing::{Listing, Rows},
    local_tree::LocalTree,
    LocalEntry, Move, Row, Scope, TreeRow,
};
use qzip_core::engine::file_workspace::{
    browse_page, directory_stamp, BrowseCursor, Directory, MANUAL_REFRESH_ONLY,
};
use std::{collections::HashSet, sync::Arc};

mod reveal;
mod revisit;
use revisit::Visit;
pub use revisit::{LocalArrival, LocalDestination};

pub type LocalBrowser = Listing<Local>;

#[derive(Clone)]
struct Page {
    start: usize,
    entries: Arc<Vec<LocalEntry>>,
}

/// Copy-on-write at page boundaries. Opening the next page never duplicates
/// file metadata held by another pane or in-flight background operation.
#[derive(Clone)]
struct Contents {
    path: String,
    parent: Option<String>,
    revision: String,
    total: usize,
    next: Option<BrowseCursor>,
    pages: Vec<Page>,
    loaded: usize,
    linked: bool,
}

impl Contents {
    fn read(path: &str) -> Result<Self, String> {
        let first = browse_page(path, None)?;
        let mut result = Self {
            path: first.path.clone(),
            parent: first.parent.clone(),
            revision: first.revision.clone(),
            total: first.total,
            next: None,
            pages: Vec::new(),
            loaded: 0,
            linked: false,
        };
        result.append(first)?;
        Ok(result)
    }

    fn same_folder(&self, other: &Self) -> bool {
        // file_workspace_stamp::directory_revision is volume:file_id:write_time.
        // A change to a sibling can advance the time without replacing the folder.
        fn identity(stamp: &str) -> Option<(u32, u64)> {
            let mut fields = stamp.split(':');
            let volume = fields.next()?.parse().ok()?;
            let id = fields.next()?.parse().ok()?;
            fields.next()?.parse::<u64>().ok()?;
            (id != 0 && fields.next().is_none()).then_some((volume, id))
        }
        self.path == other.path
            && (self.path.is_empty()
                || identity(&self.revision).is_some_and(|id| Some(id) == identity(&other.revision)))
    }

    fn append(&mut self, page: Directory) -> Result<(), String> {
        if page.path != self.path
            || page.revision != self.revision
            || page.total != self.total
            || self.next.is_some() && self.next == page.next
            || page.entries.is_empty() && page.next.is_some()
            || self.loaded + page.entries.len() > self.total
            || (self.loaded + page.entries.len() == self.total) != page.next.is_none()
        {
            return Err("文件夹已变更，请刷新后继续浏览。".into());
        }
        self.linked |= page.entries.iter().any(|entry| entry.linked);
        self.next = page.next;
        let start = self.loaded;
        self.loaded += page.entries.len();
        self.pages.push(Page {
            start,
            entries: Arc::new(page.entries),
        });
        Ok(())
    }

    fn more(&mut self) -> Result<bool, String> {
        let Some(cursor) = self.next.clone() else {
            return Ok(false);
        };
        self.append(browse_page(&self.path, Some(cursor))?)?;
        Ok(true)
    }

    fn get(&self, id: usize) -> &LocalEntry {
        let page = if self.pages.len() == 1 {
            &self.pages[0]
        } else {
            &self.pages[self.pages.partition_point(|p| p.start <= id) - 1]
        };
        &page.entries[id - page.start]
    }

    fn record(&self, tree: &mut LocalTree, expand: bool) {
        tree.record(
            &self.path,
            &self.revision,
            self.pages.iter().flat_map(|p| p.entries.iter()),
            self.next.as_ref(),
            expand,
        );
    }
}

#[derive(Clone)]
pub struct Local {
    contents: Arc<Contents>,
    history: Arc<History<Visit>>,
    tree: Arc<LocalTree>,
    failed: bool,
}

impl Rows for Local {
    fn describe(&self, id: usize) -> Row<'_> {
        let item = self.contents.get(id);
        Row {
            name: &item.path,
            leaf: &item.name,
            is_dir: item.is_dir,
            size: Some(item.size),
            packed_size: None,
            encrypted: false,
            entry: None,
        }
    }

    fn selectable(&self, id: usize) -> bool {
        !self.contents.linked || !self.contents.get(id).linked
    }

    fn has_exclusions(&self) -> bool {
        self.contents.linked
    }

    fn candidates(&self, _: bool, _: Option<Scope>) -> Vec<usize> {
        (0..self.contents.loaded).collect()
    }

    fn search_text(&self, id: usize, _: Scope) -> &str {
        &self.contents.get(id).name
    }
}

impl LocalBrowser {
    /// An empty path deliberately means "此电脑". Hand every other spelling
    /// to the core so ordinary paths are pinned and no link is traversed.
    pub fn open(path: &str) -> Result<Self, String> {
        Ok(Self::from_contents(Contents::read(path)?))
    }

    fn from_contents(contents: Contents) -> Self {
        let history = Arc::new(History::new(Visit::new(&contents.path)));
        let mut tree = LocalTree::default();
        contents.record(&mut tree, true);
        Self::from_source(Local {
            contents: Arc::new(contents),
            history,
            tree: Arc::new(tree),
            failed: false,
        })
    }

    pub fn path(&self) -> &str {
        &self.source.contents.path
    }
    pub fn parent(&self) -> Option<&str> {
        self.source.contents.parent.as_deref()
    }
    pub fn revision(&self) -> &str {
        &self.source.contents.revision
    }
    pub fn total(&self) -> usize {
        self.source.contents.total
    }
    pub fn loaded(&self) -> usize {
        self.source.contents.loaded
    }
    pub fn has_more(&self) -> bool {
        self.source.contents.next.is_some()
    }
    pub fn failed(&self) -> bool {
        self.source.failed
    }
    pub fn row(&self, i: usize) -> Option<&LocalEntry> {
        Some(self.source.contents.get(self.id(i)?))
    }

    /// A replacement review must also see rows hidden by a filter or sort.
    pub(crate) fn loaded_rows(&self) -> impl Iterator<Item = &LocalEntry> {
        self.source
            .contents
            .pages
            .iter()
            .flat_map(|p| p.entries.iter())
    }

    pub fn selected_paths(&self) -> Vec<String> {
        self.selected_indices()
            .map(|i| self.source.contents.get(self.ids()[i]).path.clone())
            .collect()
    }

    pub fn load_more(&mut self) -> Result<bool, String> {
        if !self.has_more() {
            return Ok(false);
        }
        let contents = Arc::make_mut(&mut self.source.contents);
        contents.more()?;
        contents.record(Arc::make_mut(&mut self.source.tree), false);
        self.reproject();
        Ok(true)
    }

    fn replace(&mut self, contents: Contents, expand: bool) {
        contents.record(Arc::make_mut(&mut self.source.tree), expand);
        self.source.contents = Arc::new(contents);
        self.source.failed = false;
        self.reset_view();
    }

    /// Bounded metadata probe for active, visible, idle panes only. The core
    /// refuses remote paths. Callers suspend automatic probing after errors.
    pub fn changed(&self, offset: usize) -> Result<bool, String> {
        if self.path().is_empty() {
            return Ok(false);
        }
        let end = offset.saturating_add(200).min(self.len());
        self.changed_rows(offset..end)
    }

    fn changed_rows(&self, rows: impl Iterator<Item = usize> + Clone) -> Result<bool, String> {
        let names: Vec<_> = rows
            .clone()
            .map(|i| self.row(i).unwrap().name.clone())
            .collect();
        let stamp = directory_stamp(self.path(), &names)?;
        Ok(stamp.revision != self.revision()
            || stamp.entries.len() != names.len()
            || stamp.entries.iter().zip(rows).any(|(entry, i)| {
                let old = self.row(i).unwrap();
                entry.name != old.name || entry.revision.as_deref() != Some(&old.revision)
            }))
    }

    /// Revalidate displayed metadata off-thread before handing a transfer
    /// to the engine, including ordinary copies without a confirmation.
    /// This supplements the engine's pins and checks, and does not replace them.
    pub(crate) fn transfer_changed(
        &self,
        source: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<bool, String> {
        let mut positions = self.selected_indices();
        let mut batch = Vec::with_capacity(200);
        loop {
            if cancelled() {
                return Err("已取消核对。".into());
            }
            if source {
                batch.clear();
                batch.extend(positions.by_ref().take(200));
                if batch.is_empty() {
                    return Ok(false);
                }
            }
            match self.changed_rows(batch.iter().copied()) {
                Ok(true) => return Ok(true),
                Ok(false) if batch.len() < 200 => return Ok(false),
                Ok(false) => {}
                // The core intentionally disables automatic probes on
                // remote locations. Here the user explicitly submitted a
                // transfer, so use the same pinned pages as a manual refresh.
                Err(reason) if reason == MANUAL_REFRESH_ONLY => {
                    let mut fresh = Contents::read(self.path())?;
                    if fresh.path != self.path()
                        || fresh.revision != self.revision()
                        || fresh.total != self.total()
                    {
                        return Ok(true);
                    }
                    while source && fresh.loaded < self.loaded() {
                        if cancelled() {
                            return Err("已取消核对。".into());
                        }
                        if !fresh.more()? {
                            break;
                        }
                    }
                    return Ok(source
                        && self.selected_indices().any(|i| {
                            let id = self.ids()[i];
                            if id >= fresh.loaded {
                                return true;
                            }
                            let old = self.source.contents.get(id);
                            let new = fresh.get(id);
                            new.linked
                                || old.path != new.path
                                || old.is_dir != new.is_dir
                                || old.revision != new.revision
                        }));
                }
                Err(reason) => return Err(reason),
            }
        }
    }

    /// Refresh previously loaded pages of this folder. A failed refresh invalidates the
    /// old selection and all old rows; never leave stale inputs actionable.
    /// Return the number of selections dropped (missing, changed or linked).
    pub fn refresh(&mut self) -> Result<usize, String> {
        self.refresh_while(|| true).map(|(lost, _)| lost)
    }

    /// Return (lost selections, folder identity could not be retained).
    /// Stop between page reads if another navigation has superseded this request.
    pub fn refresh_while(&mut self, current: impl Fn() -> bool) -> Result<(usize, bool), String> {
        if !current() {
            return Err("已停止读取。".into());
        }
        self.refresh_from(Contents::read(self.path()), current)
    }

    fn refresh_from(
        &mut self,
        first: Result<Contents, String>,
        current: impl Fn() -> bool,
    ) -> Result<(usize, bool), String> {
        let result = first.and_then(|mut fresh| {
            let same = self.source.contents.same_folder(&fresh);
            while same && fresh.loaded < self.loaded() && current() && fresh.more()? {}
            Ok((fresh, same))
        });
        if !current() {
            return Err("已停止读取。".into());
        }
        let (fresh, same) = match result {
            Ok(value) => value,
            Err(error) => {
                self.source.failed = true;
                let contents = Arc::make_mut(&mut self.source.contents);
                contents.revision.clear();
                contents.pages.clear();
                contents.loaded = 0;
                contents.total = 0;
                contents.next = None;
                contents.linked = false;
                Arc::make_mut(&mut self.source.tree).invalidate(&contents.path);
                self.reset_view();
                return Err(error);
            }
        };
        let old = self.clone();
        if !same {
            // Row revisions only include attributes, length and write time.
            // A replacement directory can have an identical set of rows.
            self.source.tree = Arc::default();
            self.replace(fresh, true);
            self.search(old.query(), old.scope());
            return Ok((old.selection_len(), !old.failed()));
        }
        self.replace(fresh, false);
        if !old.query().is_empty() {
            // A filter has its own selection. Restore both projections with
            // revision checks, so clearing the filter neither resurrects
            // changed files nor discards unrelated, still valid selections.
            let mut unfiltered = old.clone();
            unfiltered.search("", old.scope());
            self.restore_local_selection(&unfiltered);
            self.search(old.query(), old.scope());
            self.clear_selection();
            self.restore_focus(None, None);
        }
        self.restore_local_selection(&old);
        Ok((
            old.selection_len().saturating_sub(self.selection_len()),
            false,
        ))
    }

    fn restore_local_selection(&mut self, old: &Self) {
        fn identity(entry: &LocalEntry) -> (&str, &str, bool) {
            (&entry.path, &entry.revision, entry.is_dir)
        }
        let selected: HashSet<_> = old
            .selected_indices()
            .map(|i| identity(old.row(i).unwrap()))
            .collect();
        let cursor = old.cursor().and_then(|i| old.row(i)).map(identity);
        let anchor = old.anchor().and_then(|i| old.row(i)).map(identity);
        if selected.is_empty() && cursor.is_none() && anchor.is_none() {
            return;
        }
        let mut next_cursor = None;
        let mut next_anchor = None;
        for i in 0..self.len() {
            let entry = self.row(i).unwrap();
            if entry.linked {
                continue;
            }
            let key = identity(entry);
            if cursor.as_ref() == Some(&key) {
                next_cursor = Some(i);
            }
            if anchor.as_ref() == Some(&key) {
                next_anchor = Some(i);
            }
            if selected.contains(&key) {
                self.select(i, true, false);
            }
        }
        self.restore_focus(next_cursor, next_anchor);
    }

    pub fn tree_len(&self) -> usize {
        self.source.tree.len()
    }
    pub fn tree_row(&self, i: usize) -> Option<TreeRow<'_>> {
        self.source.tree.row(i)
    }
    pub fn tree_position(&self, path: &str) -> Option<usize> {
        self.source.tree.position(path)
    }
    pub fn tree_has_more(&self, path: &str) -> bool {
        self.source.tree.has_more(path)
    }
    pub fn toggle_tree(&mut self, path: &str) -> Result<bool, String> {
        Arc::make_mut(&mut self.source.tree).toggle(path, &self.source.contents.path)
    }
    pub fn tree_load_more(&mut self, path: &str) -> Result<bool, String> {
        Arc::make_mut(&mut self.source.tree).more(path, &self.source.contents.path)
    }
    pub fn tree_move(
        &mut self,
        i: usize,
        motion: Move,
        page_rows: usize,
    ) -> Result<Option<usize>, String> {
        Arc::make_mut(&mut self.source.tree).navigate(
            i,
            motion,
            page_rows,
            &self.source.contents.path,
        )
    }
}

#[cfg(test)]
mod snapshots;

#[cfg(test)]
mod tests {
    use super::*;

    /// In-memory metadata only. No reparse point is touched by this test.
    #[test]
    fn links_are_excluded_from_click_keyboard_range_and_tree_navigation() {
        let path = "X:\\virtual";
        let entries: Vec<_> = (0..5)
            .map(|i| LocalEntry {
                name: format!("item{i}"),
                path: format!("{path}\\item{i}"),
                is_dir: true,
                linked: i % 2 == 0,
                size: 0,
                revision: i.to_string(),
            })
            .collect();
        let contents = Contents {
            path: path.into(),
            parent: None,
            revision: "fake".into(),
            total: 5,
            loaded: 5,
            next: None,
            linked: true,
            pages: vec![Page {
                start: 0,
                entries: Arc::new(entries),
            }],
        };
        let mut tree = LocalTree::default();
        contents.record(&mut tree, true);
        let mut view = LocalBrowser::from_source(Local {
            contents: Arc::new(contents),
            history: Arc::new(History::new(Visit::new(path))),
            tree: Arc::new(tree),
            failed: false,
        });
        assert_eq!(view.tree_len(), 4);
        assert_eq!(view.tree_row(2).unwrap().leaf, "item1");
        view.select(0, false, false);
        assert_eq!(view.selection_len(), 0);
        assert_eq!(view.move_cursor(Move::Home, 1, 5, false, false), Some(1));
        assert_eq!(view.move_cursor(Move::Down, 1, 5, false, true), Some(3));
        assert_eq!(view.selected_indices().collect::<Vec<_>>(), [1, 3]);
        assert_eq!(view.move_cursor(Move::End, 1, 5, true, false), Some(3));
        view.invert_selection();
        assert_eq!(view.selection_len(), 0);
        view.select_all();
        assert_eq!(view.selection_len(), 2);
        view.select_mask("*", true);
        assert_eq!(view.selection_len(), 2);
    }
}
