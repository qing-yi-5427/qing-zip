//! Lazily loaded local directory tree. Only a user opening or expanding an
//! item triggers enumeration. Painting rows never touches the filesystem.
use crate::{LocalEntry, Move, TreeRow};
use qzip_core::engine::file_workspace::{browse_page, BrowseCursor, Directory};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone)]
struct Location {
    path: Arc<str>,
    label: Arc<str>,
}

#[derive(Default, Clone)]
struct Children {
    entries: Vec<Location>,
    next: Option<BrowseCursor>,
    revision: String,
}

#[derive(Clone)]
struct Item {
    location: Location,
    parent: Option<usize>,
    depth: usize,
    position: usize,
    siblings: usize,
    expanded: bool,
    has_children: bool,
}

#[derive(Clone, Default)]
pub(crate) struct LocalTree {
    children: HashMap<Arc<str>, Arc<Children>>,
    expanded: HashSet<Arc<str>>,
    rows: Arc<Vec<Item>>,
}

impl LocalTree {
    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn row(&self, i: usize) -> Option<TreeRow<'_>> {
        let item = self.rows.get(i)?;
        Some(TreeRow {
            path: &item.location.path,
            leaf: &item.location.label,
            depth: item.depth,
            expanded: item.expanded,
            has_children: item.has_children,
            position: item.position,
            siblings: item.siblings,
        })
    }

    pub(crate) fn position(&self, path: &str) -> Option<usize> {
        self.rows
            .iter()
            .position(|item| item.location.path.as_ref() == path)
    }

    fn rebuild(&mut self, current: &str) {
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        let label = current
            .rsplit(['/', '\\'])
            .find(|name| !name.is_empty())
            .unwrap_or(current);
        let roots = [
            Location {
                path: "".into(),
                label: "此电脑".into(),
            },
            Location {
                path: current.into(),
                label: label.into(),
            },
        ];
        for (i, root) in roots.into_iter().enumerate() {
            if seen.contains(&root.path) {
                continue;
            }
            if i == 1 {
                // A manually entered folder may not have an enumerated chain
                // of ancestors. Keep it reachable as a second root.
                let first: &mut Item = &mut rows[0];
                first.siblings = 2;
            }
            let mut stack = vec![(root, None, 0, i + 1, i + 1)];
            while let Some((location, parent, depth, position, siblings)) = stack.pop() {
                if !seen.insert(location.path.clone()) {
                    continue;
                }
                let known = self.children.get(&location.path);
                let has_children =
                    known.is_none_or(|items| !items.entries.is_empty() || items.next.is_some());
                let expanded = has_children && self.expanded.contains(&location.path);
                if let Some(items) = known.filter(|_| expanded) {
                    let parent = Some(rows.len());
                    for (child, entry) in items.entries.iter().enumerate().rev() {
                        stack.push((
                            entry.clone(),
                            parent,
                            depth + 1,
                            child + 1,
                            items.entries.len(),
                        ));
                    }
                }
                rows.push(Item {
                    location,
                    parent,
                    depth,
                    position,
                    siblings,
                    expanded,
                    has_children,
                });
            }
        }
        self.rows = Arc::new(rows);
    }

    pub(crate) fn record<'a>(
        &mut self,
        path: &str,
        revision: &str,
        entries: impl Iterator<Item = &'a LocalEntry>,
        next: Option<&BrowseCursor>,
        expand: bool,
    ) {
        let mut add = Children {
            revision: revision.into(),
            ..Default::default()
        };
        let mut at_directory = false;
        for entry in entries {
            at_directory = entry.is_dir;
            if entry.is_dir && !entry.linked {
                add.entries.push(Location {
                    path: entry.path.as_str().into(),
                    label: entry.name.as_str().into(),
                });
            }
            // Native pages always group directories before files.
            if !entry.is_dir {
                break;
            }
        }
        if at_directory {
            add.next = next.cloned();
        }
        let keep = self.children.get(path).is_some_and(|previous| {
            !revision.is_empty()
                && previous.revision == revision
                && previous.entries.len() > add.entries.len()
        });
        if !keep {
            self.children.insert(path.into(), Arc::new(add));
        }
        if expand {
            self.expanded.insert(path.into());
        }
        self.rebuild(path);
    }

    pub(crate) fn invalidate(&mut self, path: &str) {
        self.children.remove(path);
        self.expanded.remove(path);
        self.rebuild(path);
    }

    fn update_page(
        &mut self,
        path: &str,
        page: Directory,
        after: Option<&BrowseCursor>,
    ) -> Result<(), String> {
        if page.path != path || page.entries.is_empty() && page.next.is_some() {
            return Err("文件夹已变更，请刷新后继续浏览".into());
        }
        if let Some(cursor) = after {
            let previous = self.children.get(path).ok_or("请重新展开文件夹")?;
            if previous.revision != page.revision
                || previous.next.as_ref() != Some(cursor)
                || page.next.as_ref() == Some(cursor)
            {
                return Err("文件夹已变更，请刷新后继续浏览".into());
            }
        } else {
            self.children
                .insert(path.into(), Arc::new(Children::default()));
        }
        let value = Arc::make_mut(self.children.get_mut(path).unwrap());
        value.next = if page.entries.last().is_some_and(|e| e.is_dir) {
            page.next
        } else {
            None
        };
        value.revision = page.revision;
        for item in page
            .entries
            .into_iter()
            .take_while(|entry| entry.is_dir)
            .filter(|e| !e.linked)
        {
            value.entries.push(Location {
                path: item.path.into(),
                label: item.name.into(),
            });
        }
        Ok(())
    }

    pub(crate) fn has_more(&self, path: &str) -> bool {
        self.children
            .get(path)
            .is_some_and(|items| items.next.is_some())
    }

    pub(crate) fn more(&mut self, path: &str, current: &str) -> Result<bool, String> {
        let Some(cursor) = self.children.get(path).and_then(|items| items.next.clone()) else {
            return Ok(false);
        };
        let page = browse_page(path, Some(cursor.clone()))?;
        self.update_page(path, page, Some(&cursor))?;
        self.expanded.insert(path.into());
        self.rebuild(current);
        Ok(true)
    }

    pub(crate) fn toggle(&mut self, path: &str, current: &str) -> Result<bool, String> {
        let Some(item) = self.position(path).map(|i| &self.rows[i]) else {
            return Ok(false);
        };
        if !item.has_children {
            return Ok(false);
        }
        if item.expanded {
            self.expanded.remove(path);
        } else {
            if !self.children.contains_key(path) {
                let page = browse_page(path, None)?;
                self.update_page(path, page, None)?;
            }
            self.expanded.insert(path.into());
        }
        self.rebuild(current);
        Ok(true)
    }

    pub(crate) fn navigate(
        &mut self,
        i: usize,
        motion: Move,
        page_rows: usize,
        current: &str,
    ) -> Result<Option<usize>, String> {
        let Some(item) = self.rows.get(i) else {
            return Ok(None);
        };
        match motion {
            Move::Left if !item.expanded => Ok(Some(item.parent.unwrap_or(i))),
            Move::Right if item.expanded => {
                let child = self
                    .rows
                    .get(i + 1)
                    .is_some_and(|row| row.parent == Some(i));
                Ok(Some(i + usize::from(child)))
            }
            Move::Left | Move::Right => {
                let path = item.location.path.clone();
                self.toggle(&path, current)?;
                Ok(self.position(&path))
            }
            _ => Ok(Some(motion.target(i, self.rows.len(), 1, page_rows))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cursor(index: u16) -> BrowseCursor {
        serde_json::from_value(serde_json::json!({
            "revision": "version", "directory": true, "name":[index]
        }))
        .unwrap()
    }

    fn page(name: &str, next: Option<BrowseCursor>) -> Directory {
        Directory {
            path: "memory".into(),
            parent: None,
            entries: vec![LocalEntry {
                name: name.into(),
                path: format!("memory/{name}"),
                is_dir: true,
                linked: false,
                size: 0,
                revision: name.into(),
            }],
            revision: "version".into(),
            total: 2,
            next,
        }
    }

    #[test]
    fn tree_paging_rejects_changed_source_revision_or_cursor_without_mutating_old_rows() {
        let mut tree = LocalTree::default();
        tree.update_page("memory", page("a", Some(cursor(97))), None)
            .unwrap();
        let mut wrong_path = page("b", None);
        wrong_path.path = "another".into();
        let mut stale = page("b", None);
        stale.revision = "new".into();
        for second in [wrong_path, stale, page("b", Some(cursor(97)))] {
            assert!(tree
                .update_page("memory", second, Some(&cursor(97)))
                .is_err());
        }
        assert!(tree
            .update_page("memory", page("c", None), Some(&cursor(98)))
            .is_err());
        assert_eq!(tree.children["memory"].entries.len(), 1);
        assert!(tree.has_more("memory"));
        tree.update_page("memory", page("b", None), Some(&cursor(97)))
            .unwrap();
        assert_eq!(tree.children["memory"].entries.len(), 2);
        assert!(!tree.has_more("memory"));
    }
}
