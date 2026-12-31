//! A single immutable projection per engine listing. Paths of implied
//! directories borrow prefixes of a descendant's name. Even a deeply nested
//! archive therefore does not allocate every possible path prefix.
use crate::{Entry, Row};
use std::{collections::HashMap, sync::Arc};

#[derive(Default, Clone, Copy, Debug, Eq, PartialEq)]
pub struct Summary {
    pub files: usize,
    /// Explicit directory records only, as in the original properties dialog.
    pub directories: usize,
    pub unknown: usize,
    pub encrypted: usize,
    pub bytes: u128,
}

impl Summary {
    fn record(&mut self, entry: &Entry) {
        if entry.is_dir {
            self.directories += 1;
        } else {
            self.files += 1;
            self.encrypted += usize::from(entry.encrypted);
            if entry.size_known {
                self.bytes += u128::from(entry.size);
            } else {
                self.unknown += 1;
            }
        }
    }
}

#[derive(Default)]
struct Node {
    owner: usize,
    end: usize,
    parent: usize,
    /// 0 for files or the virtual root. All other directory indices start at 1.
    directory: usize,
}

#[derive(Default)]
struct Directory {
    /// Files in source order while building. After build_tree, the same
    /// directory order as the tree is prepended for normal folder views.
    children: Vec<usize>,
    /// Exact byte order for case-sensitive binary lookup only.
    branches: Vec<usize>,
    tree: usize,
}

pub(crate) struct Branch {
    pub(crate) node: usize,
    pub(crate) depth: usize,
    pub(crate) position: usize,
    pub(crate) siblings: usize,
    /// First preorder row outside this subtree.
    pub(crate) end: usize,
}

pub(crate) struct Index {
    pub(crate) entries: Arc<Vec<Entry>>,
    // Empty for canonical listings. Allocate the offset table only when a
    // member actually needs another spelling for display and selection.
    aliases: Vec<Option<Box<str>>>,
    nodes: Vec<Node>,
    directories: Vec<Directory>,
    /// Only allocated for encrypted listings, one bit per directory.
    /// Directory 0 represents the entire archive.
    protected: Vec<u64>,
    pub(crate) tree: Vec<Branch>,
    pub(crate) summary: Summary,
    pub(crate) ambiguous: bool,
}

/// Match the engine's selection spelling, including POSIX "./" roots.
/// Retain the original Entry for metadata and all archive validation.
fn alias(entry: &Entry) -> Option<Box<str>> {
    let name = &entry.name;
    if !name.contains('\\')
        && !name.starts_with("./")
        && !name.starts_with('/')
        && !name.contains("//")
        && name.ends_with('/') == entry.is_dir
    {
        return None;
    }
    let slash = name.replace('\\', "/");
    let mut path = slash.trim_start_matches("./").trim_matches('/').to_owned();
    if path.contains("//") {
        path = path
            .split('/')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/");
    }
    if entry.is_dir && !path.is_empty() {
        path.push('/');
    }
    Some(path.into_boxed_str())
}

/// Mark a directory and its ancestors once, even for overlapping selections.
/// Directories precede descendants in the arena; no recursion or path splits.
fn mark_protected(bits: &mut Vec<u64>, nodes: &[Node], mut id: usize) {
    loop {
        let dir = nodes[id].directory;
        let (word, bit) = (dir / 64, 1u64 << (dir % 64));
        if bits.len() <= word {
            bits.resize(word + 1, 0);
        }
        if bits[word] & bit != 0 {
            break;
        }
        bits[word] |= bit;
        if id == 0 {
            break;
        }
        id = nodes[id].parent;
    }
}

impl Index {
    pub(crate) fn contains_encrypted(&self, id: usize) -> bool {
        let node = &self.nodes[id];
        if id != 0 && node.directory == 0 {
            return self.entries[node.owner].encrypted;
        }
        let dir = node.directory;
        self.protected
            .get(dir / 64)
            .is_some_and(|word| word & (1u64 << (dir % 64)) != 0)
    }

    pub(crate) fn member(&self, offset: usize) -> Option<(&str, &Entry)> {
        let entry = self.entries.get(offset)?;
        let name = self.spelling(offset, entry);
        Some((name, entry))
    }

    pub(crate) fn archive_members(&self) -> impl Iterator<Item = (&str, &Entry)> {
        self.entries
            .iter()
            .enumerate()
            .map(|(offset, entry)| (self.spelling(offset, entry), entry))
    }

    fn spelling<'a>(&'a self, offset: usize, entry: &'a Entry) -> &'a str {
        self.aliases.get(offset).and_then(Option::as_deref).unwrap_or(&entry.name)
    }

    pub(crate) fn build(entries: Arc<Vec<Entry>>) -> Self {
        let mut summary = Summary::default();
        let mut aliases = Vec::new();
        for (offset, entry) in entries.iter().enumerate() {
            summary.record(entry);
            if let Some(name) = alias(entry) {
                if aliases.is_empty() {
                    aliases.resize_with(entries.len(), || None);
                }
                aliases[offset] = Some(name);
            }
        }
        let mut nodes = Vec::with_capacity(entries.len() + 1);
        nodes.push(Node::default());
        let mut directories = vec![Directory::default()];
        // Intern only while building. The map borrows complete components, not
        // every path prefix, and never survives into the rendered listing.
        let mut seen = HashMap::<(usize, &str), usize>::with_capacity(entries.len());
        let mut ambiguous = false;
        let mut protected = Vec::new();
        for (owner, entry) in entries.iter().enumerate() {
            let alternate = aliases.get(owner).and_then(Option::as_deref);
            let name = alternate.unwrap_or(&entry.name);
            if name.is_empty() {
                if entry.encrypted {
                    mark_protected(&mut protected, &nodes, 0);
                }
                if !entry.is_dir {
                    ambiguous = true;
                }
                continue;
            }
            if alternate.is_some()
                && (entry.name.starts_with(['/', '\\'])
                    || entry.name.contains("//")
                    || entry.name.contains("\\\\")
                    || entry.name.contains("/\\")
                    || entry.name.contains("\\/")
                    || !entry.is_dir && entry.name.ends_with(['/', '\\']))
            {
                ambiguous = true;
            }
            let mut parent = 0;
            let mut end = 0;
            for component in name.split_inclusive('/') {
                end += component.len();
                let key = (parent, component);
                if let Some(&existing) = seen.get(&key) {
                    if end == name.len() {
                        let previous = &mut nodes[existing];
                        if entry.is_dir {
                            previous.owner = owner;
                        } else {
                            // The engine numbers colliding ZIP members. If a
                            // different format supplies indistinguishable file
                            // aliases, keep both visible but reject path actions.
                            ambiguous = true;
                            let node = nodes.len();
                            nodes.push(Node {
                                owner,
                                end,
                                parent,
                                directory: 0,
                            });
                            directories[nodes[parent].directory].children.push(node);
                        }
                    }
                    parent = existing;
                    continue;
                }
                let node = nodes.len();
                let folder = component.ends_with('/');
                let directory = if folder {
                    directories.push(Directory::default());
                    directories.len() - 1
                } else {
                    0
                };
                nodes.push(Node {
                    owner,
                    end,
                    parent,
                    directory,
                });
                seen.insert(key, node);
                let dir = &mut directories[nodes[parent].directory];
                if folder {
                    dir.branches.push(node);
                } else {
                    dir.children.push(node);
                }
                parent = node;
            }
            if entry.encrypted {
                let folder = if entry.is_dir {
                    parent
                } else {
                    nodes[parent].parent
                };
                mark_protected(&mut protected, &nodes, folder);
            }
        }
        drop(seen);
        let mut index = Self {
            entries,
            aliases,
            nodes,
            directories,
            protected,
            tree: Vec::new(),
            summary,
            ambiguous,
        };
        index.build_tree();
        index
    }

    fn build_tree(&mut self) {
        let mut stack = vec![(0, 0, 1, 1)];
        let mut parents: Vec<usize> = Vec::new();
        self.tree.reserve(self.directories.len());
        while let Some((node, depth, position, siblings)) = stack.pop() {
            while parents.len() > depth {
                self.tree[parents.pop().unwrap()].end = self.tree.len();
            }
            let dir = self.nodes[node].directory;
            self.directories[dir].tree = self.tree.len();
            parents.push(self.tree.len());
            self.tree.push(Branch {
                node,
                depth,
                position,
                siblings,
                end: self.directories.len(),
            });
            if self.directories[dir].branches.is_empty() {
                continue;
            }
            let mut branches = std::mem::take(&mut self.directories[dir].branches);
            let mut children = std::mem::take(&mut self.directories[dir].children);
            branches.sort_unstable_by(|&a, &b| self.leaf(a).cmp(self.leaf(b)));
            let count = branches.len();
            children.extend_from_slice(&branches);
            children.rotate_right(count);
            let folders = &mut children[..count];
            crate::sorting::siblings(self, folders);
            for (i, &child) in folders.iter().enumerate().rev() {
                stack.push((child, depth + 1, i + 1, count));
            }
            self.directories[dir].children = children;
            self.directories[dir].branches = branches;
        }
    }

    pub(crate) fn is_dir(&self, id: usize) -> bool {
        self.nodes[id].directory != 0
    }
    pub(crate) fn parent(&self, id: usize) -> usize {
        self.nodes[id].parent
    }

    pub(crate) fn path(&self, id: usize) -> &str {
        if id == 0 {
            return "";
        }
        let node = &self.nodes[id];
        let name = self.spelling(node.owner, &self.entries[node.owner]);
        &name[..node.end]
    }

    pub(crate) fn leaf(&self, id: usize) -> &str {
        if id == 0 {
            return "";
        }
        let node = &self.nodes[id];
        let start = self.nodes[node.parent].end;
        let end = node.end - usize::from(node.directory != 0);
        &self.path(id)[start..end]
    }

    pub(crate) fn find_directory(&self, path: &str) -> Option<usize> {
        let mut node = 0;
        for part in path.split(['/', '\\']).filter(|s| !s.is_empty()) {
            if node == 0 && part == "." {
                continue;
            }
            let branches = &self.directories[self.nodes[node].directory].branches;
            let pos = branches
                .binary_search_by(|&id| self.leaf(id).cmp(part))
                .ok()?;
            node = branches[pos];
        }
        Some(node)
    }

    pub(crate) fn tree_position(&self, id: usize) -> usize {
        self.directories[self.nodes[id].directory].tree
    }

    pub(crate) fn folder_count(&self, folder: usize) -> usize {
        self.directories[self.nodes[folder].directory]
            .branches
            .len()
    }

    pub(crate) fn child_names(&self, folder: usize) -> impl Iterator<Item = &str> {
        self.directories[self.nodes[folder].directory]
            .children
            .iter()
            .map(|&id| self.leaf(id))
    }

    pub(crate) fn children(&self, folder: usize, recursive: bool) -> Vec<usize> {
        if recursive && folder == 0 {
            return (1..self.nodes.len()).collect();
        }
        let tree = self.tree_position(folder);
        let end = if recursive {
            self.tree[tree].end
        } else {
            tree + 1
        };
        let mut ids = Vec::new();
        for branch in &self.tree[tree..end] {
            ids.extend_from_slice(&self.directories[self.nodes[branch.node].directory].children);
        }
        ids
    }

    fn explicit(&self, id: usize) -> Option<&Entry> {
        let node = &self.nodes[id];
        let entry = &self.entries[node.owner];
        let owner = self.spelling(node.owner, entry);
        (node.end == owner.len()).then_some(entry)
    }

    pub(crate) fn row(&self, id: usize) -> Row<'_> {
        let is_dir = self.nodes[id].directory != 0;
        let entry = self.explicit(id);
        let size = if is_dir {
            Some(0)
        } else {
            entry.filter(|e| e.size_known).map(|e| e.size)
        };
        let mut row = Row {
            name: self.path(id),
            leaf: self.leaf(id),
            is_dir,
            size,
            packed_size: None,
            encrypted: entry.is_some_and(|e| e.encrypted),
            entry,
        };
        if let Some(entry) = entry {
            if !row.shared_compression() && (entry.packed_size > 0 || size == Some(0)) {
                row.packed_size = Some(entry.packed_size);
            }
        }
        row
    }

    /// Traverse the parent-first arena once, counting overlapping selections
    /// only once. Do not synthesize files from projected directory metadata.
    pub(crate) fn selected_summary(
        &self,
        selected: impl Iterator<Item = usize>,
        mut visit: impl FnMut(usize),
    ) -> Summary {
        let mut included = vec![false; self.nodes.len()];
        for id in selected {
            included[id] = true;
        }
        let mut result = Summary::default();
        for (id, node) in self.nodes.iter().enumerate().skip(1) {
            if included[id] || included[node.parent] {
                included[id] = true;
                visit(id);
                if let Some(entry) = self.explicit(id) {
                    result.record(entry);
                }
            }
        }
        result
    }
}
