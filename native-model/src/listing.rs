use crate::selection::{matches_mask, Selection};
use crate::{sorting, Column, Entry, Move};
use memchr::{memchr2_iter, memmem};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub enum Scope {
    #[default]
    Folder,
    Archive,
}

/// Borrowed display data. For an implied directory there is no backing Entry.
/// A path from this view is never a local path for writing extracted data.
#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    pub name: &'a str,
    pub leaf: &'a str,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub packed_size: Option<u64>,
    pub encrypted: bool,
    pub entry: Option<&'a Entry>,
}

/// Compressed TAR members share the wrapper stream. A zero in this
/// column is not a measured per-file compressed size.
pub fn shared_compression(entry: &Entry) -> bool {
    entry.packed_size == 0
        && matches!(
            entry.method.as_str(),
            "TAR + gzip" | "TAR + bzip2" | "TAR + xz" | "TAR + zstd" | "TAR + lzma"
        )
}

impl<'a> Row<'a> {
    pub fn extension(&self) -> &'a str {
        if self.is_dir {
            return "";
        }
        self.leaf.rsplit_once('.').map_or("", |(_, ext)| ext)
    }

    /// A display group, never a decoder choice or a filesystem extension.
    /// Preserve the final suffix for unrelated files such as notes.001.
    pub fn type_label(&self) -> &'a str {
        self.type_group().0
    }

    // Tag compound names so a literal suffix like ".7Z 分卷" cannot join
    // a volume group just because its displayed text is identical.
    pub(crate) fn type_group(&self) -> (&'a str, bool) {
        if self.is_dir {
            return ("", false);
        }
        let Some((stem, ext)) = self.leaf.rsplit_once('.') else {
            return ("", false);
        };
        let Some((_, inner)) = stem.rsplit_once('.') else {
            return (ext, false);
        };
        if (3..=6).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_digit()) {
            for (kind, label) in [
                ("7z", "7Z 分卷"),
                ("zip", "ZIP 分卷"),
                ("zipx", "ZIPX 分卷"),
                ("rar", "RAR 分卷"),
                ("tar", "TAR 分卷"),
            ] {
                if inner.eq_ignore_ascii_case(kind) {
                    return (label, true);
                }
            }
        } else if inner.eq_ignore_ascii_case("tar")
            && [
                "gz", "gzip", "bz2", "bzip2", "xz", "lzma", "zst", "zstd", "lz4", "lz", "z", "br",
                "brotli",
            ]
            .iter()
            .any(|suffix| ext.eq_ignore_ascii_case(suffix))
        {
            return (&self.leaf[stem.len() - inner.len()..], true);
        }
        (ext, false)
    }

    pub fn shared_compression(&self) -> bool {
        self.entry.is_some_and(shared_compression)
    }

    pub(crate) fn text(&self, column: Column) -> &'a str {
        let Some(entry) = self.entry else { return "" };
        match column {
            Column::Modified => &entry.modified,
            Column::Created => &entry.created,
            Column::Accessed => &entry.accessed,
            Column::Crc => &entry.crc,
            Column::Method => &entry.method,
            Column::Attributes => &entry.attributes,
            Column::Comment => &entry.comment,
            _ => "",
        }
    }
}

pub trait Rows {
    fn describe(&self, id: usize) -> Row<'_>;
    fn leaf(&self, id: usize) -> &str {
        self.describe(id).leaf
    }
    fn is_dir(&self, id: usize) -> bool {
        self.describe(id).is_dir
    }
    fn selectable(&self, _id: usize) -> bool {
        true
    }
    fn has_exclusions(&self) -> bool {
        false
    }
    /// True only if each full name within a directory/file group is unique.
    fn unique_paths(&self) -> bool {
        false
    }
    /// Fresh non-recursive candidates can share the tree's ascending
    /// directory prefix. No promise about flat, searched or reordered rows.
    fn ordered_folder_count(&self) -> usize {
        0
    }
    /// A search includes every candidate of the same unfiltered view,
    /// potentially with extra rows from descendants or outside the folder.
    fn candidates(&self, flat: bool, search: Option<Scope>) -> Vec<usize>;
    fn search_text(&self, id: usize, scope: Scope) -> &str;
}

/// Keep the measured list alive for exact restoration after clearing a search.
#[derive(Clone, Default)]
struct Projection {
    ids: Arc<Vec<usize>>,
    selection: Selection,
}

impl Projection {
    fn remap(&self, ids: Vec<usize>) -> Self {
        self.remap_to(Arc::new(ids))
    }

    fn remap_to(&self, ids: Arc<Vec<usize>>) -> Self {
        if Arc::ptr_eq(&self.ids, &ids) {
            return self.clone();
        }
        Self {
            selection: self.selection.remap(&self.ids, &ids),
            ids,
        }
    }
}

/// A checkbox drag can only operate on the exact projection it started on.
/// The initial bitmap is shared until the first toggle, with no path copies.
pub struct CheckRange {
    before: Projection,
    start: usize,
    last: usize,
    checked: bool,
}

/// Lightweight snapshot. The source owns the listing, not mutable UI state.
#[derive(Clone)]
pub struct Listing<S> {
    pub(crate) source: S,
    current: Projection,
    origin: Option<Projection>,
    query: Arc<str>,
    scope: Scope,
    column: Column,
    descending: bool,
    pub(crate) flat: bool,
}

impl<S: Rows> Listing<S> {
    pub(crate) fn from_source(source: S) -> Self {
        let mut result = Self {
            source,
            current: Projection::default(),
            origin: None,
            query: Arc::default(),
            scope: Scope::Folder,
            column: Column::Name,
            descending: false,
            flat: false,
        };
        result.reset_view();
        result
    }

    pub fn len(&self) -> usize {
        self.current.ids.len()
    }
    pub fn is_empty(&self) -> bool {
        self.current.ids.is_empty()
    }
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn scope(&self) -> Scope {
        self.scope
    }
    pub fn column(&self) -> Column {
        self.column
    }
    pub fn descending(&self) -> bool {
        self.descending
    }
    pub fn selected(&self, i: usize) -> bool {
        self.current.selection.contains(i)
    }
    pub fn selected_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.current.selection.indices()
    }
    pub fn selection_len(&self) -> usize {
        self.current.selection.len()
    }
    pub fn cursor(&self) -> Option<usize> {
        self.current.selection.cursor
    }
    pub fn anchor(&self) -> Option<usize> {
        self.current.selection.anchor
    }
    pub(crate) fn id(&self, pos: usize) -> Option<usize> {
        self.current.ids.get(pos).copied()
    }
    pub(crate) fn ids(&self) -> &[usize] {
        &self.current.ids
    }

    pub fn position(&self, name: &str) -> Option<usize> {
        self.current
            .ids
            .iter()
            .position(|&id| self.source.describe(id).name == name)
    }

    // A stronger identity check can invalidate a path even though the visible
    // row metadata was unchanged. Do not resurrect it when clearing a filter.
    pub(crate) fn forget_selection(&mut self, name: &str) {
        for view in std::iter::once(&mut self.current).chain(self.origin.iter_mut()) {
            let Some(pos) = view
                .ids
                .iter()
                .position(|&id| self.source.describe(id).name == name)
            else {
                continue;
            };
            let selection = &mut view.selection;
            selection.set(pos, false);
            selection.cursor = selection.cursor.filter(|&i| i != pos);
            selection.anchor = selection.anchor.filter(|&i| i != pos);
        }
    }

    pub(crate) fn restore_focus(&mut self, cursor: Option<usize>, anchor: Option<usize>) {
        self.current.selection.cursor = cursor;
        self.current.selection.anchor = anchor;
    }

    pub fn focus(&mut self, pos: usize) -> bool {
        if !self.id(pos).is_some_and(|id| self.source.selectable(id)) {
            return false;
        }
        self.current.selection.cursor = Some(pos);
        true
    }

    pub fn select(&mut self, pos: usize, ctrl: bool, shift: bool) {
        let ids = &self.current.ids;
        self.current.selection.select(pos, ctrl, shift, |i| {
            ids.get(i).is_some_and(|&id| self.source.selectable(id))
        });
    }

    pub fn start_check_range(&mut self, index: usize) -> Option<CheckRange> {
        if !self.id(index).is_some_and(|id| self.source.selectable(id)) {
            return None;
        }
        let before = self.current.clone();
        self.select(index, true, false);
        Some(CheckRange {
            before,
            start: index,
            last: index,
            checked: self.selected(index),
        })
    }

    /// Only touch rows between the last and current hits. Shrinking the range
    /// must restore mixed selections, including when crossing back over start.
    pub fn extend_check_range(&mut self, range: &mut CheckRange, index: usize) -> bool {
        if !Arc::ptr_eq(&self.current.ids, &range.before.ids)
            || !self.id(index).is_some_and(|id| self.source.selectable(id))
        {
            return false;
        }
        let active = range.start.min(index)..=range.start.max(index);
        for pos in range.last.min(index)..=range.last.max(index) {
            if self.source.selectable(self.current.ids[pos]) {
                let checked = if active.contains(&pos) {
                    range.checked
                } else {
                    range.before.selection.contains(pos)
                };
                self.current.selection.set(pos, checked);
            }
        }
        self.current.selection.cursor = Some(index);
        range.last = index;
        true
    }

    pub fn cancel_check_range(&mut self, range: CheckRange) {
        if Arc::ptr_eq(&self.current.ids, &range.before.ids) {
            self.current.selection = range.before.selection;
        }
    }

    /// A context click on an already selected row preserves a range.
    pub fn context_select(&mut self, pos: usize) {
        if self.selected(pos) {
            self.focus(pos);
        } else {
            self.select(pos, false, false);
        }
    }

    pub fn clear_selection(&mut self) {
        self.current.selection.clear();
        self.current.selection.anchor = None;
    }

    pub fn select_all(&mut self) {
        self.change_all(false);
    }
    pub fn invert_selection(&mut self) {
        self.change_all(true);
    }

    fn change_all(&mut self, invert: bool) {
        self.current.selection.all(self.len(), invert);
        if self.source.has_exclusions() {
            for (i, &id) in self.current.ids.iter().enumerate() {
                if !self.source.selectable(id) {
                    self.current.selection.set(i, false);
                }
            }
        }
    }

    fn select_matching(&mut self, on: bool, predicate: impl Fn(Row<'_>) -> bool) {
        for (i, &id) in self.current.ids.iter().enumerate() {
            if self.source.selectable(id) && predicate(self.source.describe(id)) {
                self.current.selection.set(i, on);
            }
        }
    }

    pub fn select_mask(&mut self, mask: &str, on: bool) {
        let mask: Vec<_> = mask.chars().collect();
        self.select_matching(on, |row| matches_mask(&mask, row.leaf));
    }

    pub fn select_type(&mut self, pos: usize, on: bool) {
        let Some(id) = self.id(pos).filter(|&id| self.source.selectable(id)) else {
            return;
        };
        let row = self.source.describe(id);
        let folder = row.is_dir;
        let (label, compound) = row.type_group();
        let folded = label.to_lowercase();
        self.select_matching(on, |item| {
            let (other, multi) = item.type_group();
            item.is_dir == folder
                && multi == compound
                && (other.eq_ignore_ascii_case(&folded)
                    || !other.is_ascii() && other.to_lowercase() == folded)
        });
    }

    pub fn move_cursor(
        &mut self,
        motion: Move,
        columns: usize,
        page_rows: usize,
        ctrl: bool,
        shift: bool,
    ) -> Option<usize> {
        if self.is_empty() {
            return None;
        }
        let cursor = self.cursor();
        let target = match (cursor, motion) {
            (None, Move::End | Move::PageDown) | (Some(_), _) => {
                motion.target(cursor.unwrap_or(0), self.len(), columns, page_rows)
            }
            _ => 0,
        };
        let backward = matches!(motion, Move::Up | Move::Left | Move::PageUp | Move::End);
        let allowed = |&i: &usize| self.source.selectable(self.current.ids[i]);
        let target = if backward {
            (0..=target)
                .rev()
                .find(allowed)
                .or_else(|| (target + 1..self.len()).find(allowed))
        } else {
            (target..self.len())
                .find(allowed)
                .or_else(|| (0..target).rev().find(allowed))
        }?;
        if ctrl && !shift {
            self.focus(target);
        } else {
            if shift && self.anchor().is_none() {
                self.current.selection.anchor = cursor;
            }
            self.select(target, ctrl, shift);
        }
        Some(target)
    }

    fn initial_order(&self) -> Vec<usize> {
        let mut ids = self.source.candidates(self.flat, None);
        let prefix = if !self.flat && self.column == Column::Name {
            self.source.ordered_folder_count()
        } else {
            0
        };
        let (folders, remaining) = ids.split_at_mut(prefix);
        // Every sibling folder has a unique exact path, even in archives
        // containing duplicate file members. Other views must sort afresh.
        if self.descending {
            folders.reverse();
        }
        self.sort_ids(remaining);
        ids
    }

    fn sort_ids(&self, ids: &mut [usize]) {
        sorting::sort(
            &self.source,
            ids,
            self.column,
            self.descending,
            self.flat,
            None,
        );
    }

    pub fn sort(&mut self, column: Column, descending: bool) {
        if self.column == column && self.descending == descending {
            return;
        }
        // Name ties are resolved by full path, then by ascending ID. If
        // paths can repeat, a reversal would invert that last tie-breaker.
        let reverse = column == Column::Name && self.column == column && self.source.unique_paths();
        self.column = column;
        self.descending = descending;
        let reorder = |order: &[usize]| {
            let mut ids = order.to_vec();
            if reverse {
                let split = ids.partition_point(|&id| self.source.is_dir(id));
                ids[..split].reverse();
                ids[split..].reverse();
                ids
            } else {
                self.sort_ids(&mut ids);
                ids
            }
        };
        let ids = Arc::new(reorder(&self.current.ids));
        let origin = self.origin.as_ref().map(|old| {
            if Arc::ptr_eq(&old.ids, &self.current.ids) {
                old.remap_to(ids.clone())
            } else {
                old.remap(reorder(&old.ids))
            }
        });
        self.current = self.current.remap_to(ids);
        self.origin = origin;
    }

    pub(crate) fn reset_view(&mut self) {
        self.query = Arc::default();
        self.origin = None;
        let ids = self.initial_order();
        self.current = Projection {
            ids: Arc::new(ids),
            selection: Selection::default(),
        };
    }

    /// Recompute after appending pages or changing flat mode. The source's
    /// row identities must be stable across the change.
    pub(crate) fn reproject(&mut self) {
        let ids = self.initial_order();
        if self.query.is_empty() {
            self.current = self.current.remap(ids);
        } else {
            let query = self.query.clone();
            let before = self.current.clone();
            self.current = self.origin.take().unwrap_or_default().remap(ids);
            self.query = Arc::default();
            self.search(&query, self.scope);
            self.current.selection = before.selection.remap(&before.ids, &self.current.ids);
        }
    }

    pub fn search(&mut self, query: &str, scope: Scope) {
        self.search_while(query, scope, || true);
    }

    /// Cancellation leaves this snapshot entirely untouched. Check once more
    /// on the UI thread before replacing a tab with the background snapshot.
    pub fn search_while(&mut self, query: &str, scope: Scope, current: impl Fn() -> bool) -> bool {
        if !current() {
            return false;
        }
        if query.is_empty() {
            self.scope = scope;
            self.query = Arc::default();
            if let Some(origin) = self.origin.take() {
                self.current = origin;
            }
            return true;
        }
        if self.query.as_ref() == query && scope == self.scope {
            return true;
        }
        let needle = query.to_lowercase();
        let narrowing = scope == self.scope
            && !self.query.is_empty()
            && needle.starts_with(&self.query.to_lowercase());
        let mut ids = if narrowing {
            self.current.ids.to_vec()
        } else {
            self.source.candidates(self.flat, Some(scope))
        };
        // Chinese, digits and punctuation normally have no case variants.
        // Keep the full fold for combining dot (the lower case of U+0130).
        let exact = needle
            .chars()
            .all(|c| !c.is_lowercase() && !c.is_uppercase() && c != '\u{307}');
        let finder = memmem::Finder::new(&needle);
        let mut removed = sorting::RemovedNames::default();
        let mut write = 0;
        for read in 0..ids.len() {
            if read % 2048 == 0 && !current() {
                return false;
            }
            let text = self.source.search_text(ids[read], scope);
            let matched = if exact {
                finder.find(text.as_bytes()).is_some()
            } else {
                matches_search(text, &needle, &finder)
            };
            if matched {
                ids[write] = ids[read];
                write += 1;
            } else if narrowing && !text.is_ascii() {
                removed.record(&self.source, ids[read]);
            }
        }
        if !current() {
            return false;
        }
        let before = if narrowing {
            &self.current
        } else {
            self.origin.as_ref().unwrap_or(&self.current)
        };
        // Search candidates are a superset of the original projection. Equal
        // counts mean identical membership, even if enumeration order differs.
        let same_range = ids.len() == before.ids.len();
        let ids = if same_range && write == ids.len() {
            before.ids.clone()
        } else {
            ids.truncate(write);
            if narrowing
                || !(same_range
                    && self.column == Column::Name
                    && sorting::reuse_name_order(&self.source, &before.ids, &mut ids))
            {
                sorting::sort(
                    &self.source,
                    &mut ids,
                    self.column,
                    self.descending,
                    self.flat,
                    narrowing.then_some(removed),
                );
            }
            if ids.len() < ids.capacity() / 4 {
                ids.shrink_to_fit();
            }
            Arc::new(ids)
        };
        if !current() {
            return false;
        }
        if self.query.is_empty() {
            self.origin = Some(self.current.clone());
        }
        self.current = self.current.remap_to(ids);
        self.query = query.into();
        self.scope = scope;
        true
    }
}

fn matches_search(value: &str, lower: &str, finder: &memmem::Finder<'_>) -> bool {
    if lower.is_ascii() {
        let byte = lower.as_bytes()[0];
        let bytes = value.as_bytes();
        if memchr2_iter(byte, byte.to_ascii_uppercase(), bytes)
            .take_while(|&i| i + lower.len() <= bytes.len())
            .any(|i| bytes[i..i + lower.len()].eq_ignore_ascii_case(lower.as_bytes()))
        {
            return true;
        }
        // A non-ASCII lowercase expansion can contain ASCII (İ, K).
        // Other non-ASCII characters cannot become part of this match.
        if value.is_ascii()
            || !value
                .chars()
                .any(|c| !c.is_ascii() && c.to_lowercase().any(|d| d.is_ascii()))
        {
            return false;
        }
    }
    finder.find(value.as_bytes()).is_some()
        || finder.find(value.to_lowercase().as_bytes()).is_some()
}
