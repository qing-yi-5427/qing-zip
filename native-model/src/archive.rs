use crate::{
    history::History,
    index::Index,
    listing::{Listing, Rows},
    Entry, Move, Row, Scope, Summary,
};
use std::{collections::HashSet, sync::Arc};

pub type Browser = Listing<Archive>;

/// Immutable snapshot of physical members, without the selection, history
/// or viewport. An offset is local to this snapshot, never a path authority.
pub struct ArchiveMembers(Arc<Index>);

impl ArchiveMembers {
    /// Index by the original listing order used by Browser::archive_members.
    pub fn get(&self, offset: usize) -> Option<(&str, &Entry)> {
        self.0.member(offset)
    }
}

/// A stable, deduplicated view of the selected paths and their descendants.
/// Keep indices into the reviewed snapshot rather than allocating display
/// names for every child in a large directory.
pub struct SelectionImpact {
    index: Arc<Index>,
    ids: Vec<usize>,
    summary: Summary,
}

impl SelectionImpact {
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn summary(&self) -> Summary {
        self.summary
    }

    pub fn row(&self, index: usize) -> Option<Row<'_>> {
        self.ids.get(index).map(|&id| self.index.row(id))
    }
}

#[derive(Clone)]
pub struct Archive {
    index: Arc<Index>,
    folder: usize,
    history: History<usize>,
    /// Visible preorder indices remain sorted even when branches are hidden.
    visible: Arc<Vec<usize>>,
    collapsed: Arc<HashSet<usize>>,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct TreeRow<'a> {
    pub path: &'a str,
    pub leaf: &'a str,
    pub depth: usize,
    pub expanded: bool,
    pub has_children: bool,
    pub position: usize,
    pub siblings: usize,
}

impl Rows for Archive {
    fn leaf(&self, id: usize) -> &str {
        self.index.leaf(id)
    }
    fn is_dir(&self, id: usize) -> bool {
        self.index.is_dir(id)
    }
    fn describe(&self, id: usize) -> Row<'_> {
        self.index.row(id)
    }

    fn ordered_folder_count(&self) -> usize {
        self.index.folder_count(self.folder)
    }

    fn unique_paths(&self) -> bool {
        !self.index.ambiguous
    }

    fn candidates(&self, flat: bool, search: Option<Scope>) -> Vec<usize> {
        self.index.children(
            if search == Some(Scope::Archive) {
                0
            } else {
                self.folder
            },
            flat || search.is_some(),
        )
    }

    fn search_text(&self, id: usize, scope: Scope) -> &str {
        let start = if scope == Scope::Folder {
            self.index.path(self.folder).len()
        } else {
            0
        };
        &self.index.path(id)[start..]
    }
}

impl Archive {
    fn new(entries: Arc<Vec<Entry>>) -> Self {
        let index = Arc::new(Index::build(entries));
        let visible = Arc::new((0..index.tree.len()).collect());
        Self {
            index,
            folder: 0,
            history: History::new(0),
            visible,
            collapsed: Arc::default(),
        }
    }

    fn show_ancestors(&mut self, mut node: usize) {
        if self.collapsed.is_empty() {
            return;
        }
        let mut changed = false;
        while node != 0 {
            node = self.index.parent(node);
            changed |= Arc::make_mut(&mut self.collapsed).remove(&self.index.tree_position(node));
        }
        if changed {
            self.rebuild_tree();
        }
    }

    fn rebuild_tree(&mut self) {
        let mut visible = Vec::new();
        let mut index = 0;
        while index < self.index.tree.len() {
            visible.push(index);
            index = if self.collapsed.contains(&index) {
                self.index.tree[index].end
            } else {
                index + 1
            };
        }
        self.visible = Arc::new(visible);
    }
}

impl Browser {
    pub fn new(entries: Arc<Vec<Entry>>) -> Self {
        Self::from_source(Archive::new(entries))
    }

    pub fn entries(&self) -> &Arc<Vec<Entry>> {
        &self.source.index.entries
    }
    /// Physical entries in listing order with their canonical selection
    /// spelling. Unlike row(), this is independent of filters and sorting.
    pub fn archive_members(&self) -> impl Iterator<Item = (&str, &Entry)> {
        self.source.index.archive_members()
    }
    pub fn member_index(&self) -> ArchiveMembers {
        ArchiveMembers(self.source.index.clone())
    }
    pub fn file_count(&self) -> usize {
        self.source.index.summary.files
    }
    pub fn folder_count(&self) -> usize {
        self.source.index.tree.len() - 1
    }
    pub fn folder(&self) -> &str {
        self.source.index.path(self.source.folder)
    }
    /// The actual children, including implied directories. Search, sorting
    /// and a flat view must not hide existing targets during an add review.
    pub fn child_names(&self) -> impl Iterator<Item = &str> {
        self.source.index.child_names(self.source.folder)
    }

    pub fn flat(&self) -> bool {
        self.flat
    }
    pub fn row(&self, i: usize) -> Option<Row<'_>> {
        self.row_with_id(i).map(|(_, row)| row)
    }

    /// Identify a rendered entry without copying its name. IDs include
    /// implied directories and are meaningful only in this archive snapshot.
    /// Compare the listing revision and projection before comparing IDs.
    pub fn row_with_id(&self, i: usize) -> Option<(usize, Row<'_>)> {
        let id = self.id(i)?;
        Some((id, self.source.index.row(id)))
    }

    pub fn set_flat(&mut self, flat: bool) {
        if flat == self.flat {
            return;
        }
        self.flat = flat;
        self.reproject();
    }

    /// These queries use the immutable listing, including explicit encrypted
    /// folders and hidden descendants. Header encryption belongs to the caller.
    pub fn archive_has_encrypted_members(&self) -> bool {
        self.source.index.contains_encrypted(0)
    }

    pub fn folder_has_encrypted_members(&self) -> bool {
        self.source.index.contains_encrypted(self.source.folder)
    }

    pub fn selection_has_encrypted_members(&self) -> bool {
        self.archive_has_encrypted_members()
            && self
                .selected_indices()
                .any(|i| self.source.index.contains_encrypted(self.ids()[i]))
    }

    pub fn selected_names(&self) -> Vec<String> {
        self.selected_indices()
            .map(|i| self.source.index.path(self.ids()[i]).to_owned())
            .collect()
    }

    /// Check before dispatching path-based commands. The engine still validates
    /// the full manifest, selected names, revision and output policy.
    pub fn check_paths(&self) -> Result<(), String> {
        if self.source.index.ambiguous {
            return Err("归档包含无法唯一定位的路径，请核对文件名和编码后重试。".into());
        }
        Ok(())
    }

    pub fn summary(&self) -> Summary {
        if self.selection_len() == 0 {
            return self.source.index.summary;
        }
        self.source
            .index
            .selected_summary(self.selected_indices().map(|i| self.ids()[i]), |_| {})
    }

    pub fn selection_impact(&self) -> Result<SelectionImpact, String> {
        self.check_paths()?;
        if self.selection_len() == 0 {
            return Err("请先选择要处理的文件或文件夹。".into());
        }
        let mut ids = Vec::with_capacity(self.selection_len());
        let summary = self
            .source
            .index
            .selected_summary(self.selected_indices().map(|i| self.ids()[i]), |id| {
                ids.push(id)
            });
        Ok(SelectionImpact {
            index: self.source.index.clone(),
            ids,
            summary,
        })
    }

    pub fn all_summary(&self) -> Summary {
        self.source.index.summary
    }

    /// Preserve browsing preferences, but never carry a selection or a
    /// reference into another revision. A missing folder returns to the root.
    pub fn refresh(&mut self, entries: Arc<Vec<Entry>>) {
        self.replace_archive(Archive::new(entries));
    }

    /// Reuse the index already prepared by a background listing operation.
    pub fn refresh_from(&mut self, listing: Browser) {
        self.replace_archive(listing.source);
    }

    fn replace_archive(&mut self, mut next: Archive) {
        next.folder = next.index.find_directory(self.folder()).unwrap_or(0);
        for &pos in self.source.collapsed.iter() {
            let path = self.source.index.path(self.source.index.tree[pos].node);
            if let Some(id) = next.index.find_directory(path) {
                let tree = next.index.tree_position(id);
                if next.index.tree[tree].end > tree + 1 {
                    Arc::make_mut(&mut next.collapsed).insert(tree);
                }
            }
        }
        if !next.collapsed.is_empty() {
            next.rebuild_tree();
        }
        next.show_ancestors(next.folder);
        next.history = History::new(next.folder);
        self.source = next;
        self.reset_view();
    }

    pub fn enter(&mut self, path: &str) -> bool {
        let Some(folder) = self.source.index.find_directory(path) else {
            return false;
        };
        self.source.history.push(folder);
        self.visit(folder);
        true
    }

    fn visit(&mut self, folder: usize) {
        self.source.folder = folder;
        self.source.show_ancestors(folder);
        self.reset_view();
    }

    pub fn up(&mut self) -> bool {
        let child = self.source.folder;
        if child == 0 {
            return false;
        }
        let parent = self.source.index.parent(child);
        self.source.history.push(parent);
        self.visit(parent);
        if let Some(i) = self.ids().iter().position(|&id| id == child) {
            self.focus(i);
        }
        true
    }

    pub fn history_index(&self) -> usize {
        self.source.history.index()
    }
    pub fn history(&self) -> impl Iterator<Item = &str> {
        self.source
            .history
            .items()
            .iter()
            .map(|&id| self.source.index.path(id))
    }
    pub fn can_back(&self) -> bool {
        self.source.history.previous().is_some()
    }
    pub fn can_forward(&self) -> bool {
        self.source.history.next().is_some()
    }
    pub fn back(&mut self) -> bool {
        self.source
            .history
            .previous()
            .is_some_and(|i| self.go_to(i))
    }
    pub fn forward(&mut self) -> bool {
        self.source.history.next().is_some_and(|i| self.go_to(i))
    }

    pub fn go_to(&mut self, i: usize) -> bool {
        let Some(&folder) = self.source.history.at(i) else {
            return false;
        };
        self.source.history.commit(i);
        self.visit(folder);
        true
    }

    /// Reveal a search result in its containing directory, keeping its focus.
    pub fn locate(&mut self, i: usize) -> bool {
        let Some(id) = self.id(i) else {
            return false;
        };
        let parent = self.source.index.parent(id);
        self.source.history.push(parent);
        self.visit(parent);
        let Some(pos) = self.ids().iter().position(|&item| item == id) else {
            return false;
        };
        self.select(pos, false, false);
        true
    }

    /// Opaque directory identity. Only comparable inside one immutable
    /// listing. Navigation guards also check the tab and listing revision.
    pub fn directory_id(&self) -> usize {
        self.source.folder
    }

    pub fn tree_len(&self) -> usize {
        self.source.visible.len()
    }

    /// Ordinal in this listing's immutable directory index. A different
    /// branch can take the same visible slot after a fold or reveal.
    pub fn tree_ordinal(&self, i: usize) -> Option<usize> {
        self.source.visible.get(i).copied()
    }

    pub fn tree_row(&self, i: usize) -> Option<TreeRow<'_>> {
        let pos = self.tree_ordinal(i)?;
        let branch = &self.source.index.tree[pos];
        let has_children = branch.end > pos + 1;
        Some(TreeRow {
            path: self.source.index.path(branch.node),
            leaf: self.source.index.leaf(branch.node),
            depth: branch.depth,
            expanded: has_children && !self.source.collapsed.contains(&pos),
            has_children,
            position: branch.position,
            siblings: branch.siblings,
        })
    }

    pub fn tree_position(&self, path: &str) -> Option<usize> {
        let id = self.source.index.find_directory(path)?;
        self.source
            .visible
            .binary_search(&self.source.index.tree_position(id))
            .ok()
    }

    pub fn toggle_tree(&mut self, path: &str) -> bool {
        let Some(i) = self.tree_position(path) else {
            return false;
        };
        self.toggle_branch(i)
    }

    fn toggle_branch(&mut self, i: usize) -> bool {
        let pos = self.source.visible[i];
        let end = self.source.index.tree[pos].end;
        if end == pos + 1 {
            return false;
        }
        let collapsed = Arc::make_mut(&mut self.source.collapsed);
        if collapsed.remove(&pos) {
            let visible = Arc::make_mut(&mut self.source.visible);
            if collapsed.is_empty() {
                visible.splice(i + 1..i + 1, pos + 1..end);
                return true;
            }
            let mut descendants = Vec::new();
            let mut next = pos + 1;
            while next < end {
                descendants.push(next);
                next = if collapsed.contains(&next) {
                    self.source.index.tree[next].end
                } else {
                    next + 1
                };
            }
            visible.splice(i + 1..i + 1, descendants);
        } else {
            collapsed.insert(pos);
            if i == 0 {
                self.source.visible = Arc::new(vec![pos]);
                return true;
            }
            let visible = Arc::make_mut(&mut self.source.visible);
            let after = visible.partition_point(|&id| id < end);
            visible.drain(i + 1..after);
        }
        true
    }

    /// Left collapses or focuses the parent. Right expands or focuses the
    /// first child. Navigation is separate from committing a folder change.
    pub fn tree_move(&mut self, i: usize, motion: Move, page_rows: usize) -> Option<usize> {
        let row = self.tree_row(i)?;
        match motion {
            Move::Left if row.expanded => {
                self.toggle_branch(i);
                Some(i)
            }
            Move::Left => {
                let node = self.source.index.tree[self.source.visible[i]].node;
                let parent = self.source.index.parent(node);
                self.source
                    .visible
                    .binary_search(&self.source.index.tree_position(parent))
                    .ok()
            }
            Move::Right if row.expanded => Some(i + 1),
            Move::Right => {
                if row.has_children {
                    self.toggle_branch(i);
                }
                Some(i)
            }
            _ => Some(motion.target(i, self.tree_len(), 1, page_rows)),
        }
    }
}
