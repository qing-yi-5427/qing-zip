//! Selection and single-step undo for the source list. Retain only removed
//! strings. Edits to surviving rows must survive a subsequent undo.
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct List {
    pub selected: HashSet<usize>,
    pub cursor: Option<usize>,
    anchor: Option<usize>,
    removed: Vec<(usize, String, String)>,
}

impl List {
    pub fn choose(&mut self, index: usize, additive: bool, range: bool) {
        self.cursor = Some(index);
        if !additive {
            self.selected.clear();
        }
        if range {
            let from = *self.anchor.get_or_insert(0);
            self.selected.extend(from.min(index)..=from.max(index));
        } else {
            self.anchor = Some(index);
            if !self.selected.insert(index) {
                self.selected.remove(&index);
            }
        }
    }

    pub fn all(&mut self, total: usize) {
        self.cursor = self
            .cursor
            .filter(|i| *i < total)
            .or((total > 0).then_some(0));
        self.anchor = self.cursor;
        self.selected = (0..total).collect();
    }

    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.cursor = None;
    }

    pub fn appended(&mut self) {
        // An append cannot renumber existing rows. Keep the selection the
        // user may have changed while the source check was in progress.
        self.removed.clear();
    }

    pub fn remove(
        &mut self,
        sources: &mut Vec<String>,
        aliases: &mut Vec<String>,
        only: Option<usize>,
    ) -> Option<usize> {
        if only.is_none() && self.selected.is_empty() || only.is_some_and(|i| i >= sources.len()) {
            return None;
        }
        self.removed.clear();
        aliases.resize(sources.len(), String::new());
        // Partition once, keeping source paths and aliases in the same order.
        let pairs = std::mem::take(sources)
            .into_iter()
            .zip(std::mem::take(aliases));
        for (i, (path, alias)) in pairs.enumerate() {
            if only.map_or_else(|| self.selected.contains(&i), |one| one == i) {
                self.removed.push((i, path, alias));
            } else {
                sources.push(path);
                aliases.push(alias);
            }
        }
        self.clear();
        let index = self.removed.first()?.0;
        self.cursor = (!sources.is_empty()).then(|| index.min(sources.len() - 1));
        Some(index)
    }

    pub fn can_undo(&self) -> bool {
        !self.removed.is_empty()
    }

    pub fn restore(
        &mut self,
        sources: &mut Vec<String>,
        aliases: &mut Vec<String>,
    ) -> Option<usize> {
        let first = self.removed.first()?.0;
        let count = sources.len() + self.removed.len();
        let mut removed = self.removed.drain(..).peekable();
        let mut keep = std::mem::take(sources)
            .into_iter()
            .zip(std::mem::take(aliases));
        sources.reserve(count);
        aliases.reserve(count);
        for index in 0..count {
            let (path, alias) = if removed.peek().is_some_and(|entry| entry.0 == index) {
                let (_, path, alias) = removed.next().unwrap();
                (path, alias)
            } else {
                keep.next().expect("source list is unchanged since removal")
            };
            sources.push(path);
            aliases.push(alias);
        }
        self.selected.clear();
        self.cursor = Some(first);
        self.anchor = Some(first);
        Some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_retains_alias_changes_and_original_order() {
        let mut files = (0..1000).map(|i| format!("{i}.txt")).collect::<Vec<_>>();
        let mut aliases = (0..1000).map(|i| format!("folder/{i}")).collect::<Vec<_>>();
        let mut list = List::default();
        list.choose(980, false, false);
        list.choose(44, false, true);
        list.choose(66, true, false);
        list.choose(999, true, false);
        assert_eq!(list.selected.len(), 937);
        assert_eq!(list.remove(&mut files, &mut aliases, None), Some(44));
        assert_eq!(files.len(), 63);
        assert_eq!(
            (&files[44], &aliases[44]),
            (&"66.txt".to_owned(), &"folder/66".to_owned())
        );
        aliases[44] = "changed".to_string();
        assert_eq!(list.restore(&mut files, &mut aliases), Some(44));
        assert_eq!(aliases[66], "changed");
        assert_eq!(files.len(), 1000);
        for i in 0..files.len() {
            assert_eq!(files[i], format!("{i}.txt"));
            if i != 66 {
                assert_eq!(aliases[i], format!("folder/{i}"));
            }
        }
        assert!(!list.can_undo());
    }

    #[test]
    fn appending_keeps_cursor_and_range_anchor_on_existing_rows() {
        let mut list = List::default();
        list.choose(4, false, false);
        list.choose(7, false, true);
        list.appended();
        assert_eq!(list.cursor, Some(7));
        assert_eq!(list.selected, (4..=7).collect());
        list.choose(2, false, true);
        assert_eq!(list.selected, (2..=4).collect());
    }

    #[test]
    fn clear_and_append_have_distinct_undo_boundaries() {
        let mut files = vec!["one".into(), "two".into()];
        let mut aliases = vec![];
        let mut list = List::default();
        list.all(files.len());
        list.remove(&mut files, &mut aliases, None);
        assert!(files.is_empty() && list.can_undo());
        list.restore(&mut files, &mut aliases);
        assert_eq!(aliases, ["", ""]);
        list.all(files.len());
        list.remove(&mut files, &mut aliases, Some(1));
        assert_eq!(files, ["one"]);
        assert_eq!(aliases, [""]);
        list.appended();
        assert!(!list.can_undo());
    }
}
