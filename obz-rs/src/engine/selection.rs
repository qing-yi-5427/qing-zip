use std::{borrow::Cow, collections::HashSet};

fn normalized(path: &str) -> Cow<'_, str> {
    // POSIX tar -C folder . stores ordinary members as ./name. Preserve the
    // engine's exact member name for extraction, but compare relative names.
    let mut relative = path;
    while let Some(tail) = relative.strip_prefix("./").or_else(|| relative.strip_prefix(".\\")) {
        if tail.is_empty() || tail.starts_with(['/', '\\']) { break; }
        relative = tail;
    }
    let path = relative;
    if path.contains('\\') {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    }
}

pub(crate) struct Selection<'a> {
    exact: HashSet<Cow<'a, str>>,
    descendants: Vec<String>,
}

impl<'a> Selection<'a> {
    pub(crate) fn new(names: &'a [String]) -> Self {
        let exact: HashSet<_> = names.iter().map(|name| normalized(name)).collect();
        let mut roots: Vec<_> = exact
            .iter()
            .map(|name| format!("{}/", name.trim_end_matches('/')))
            .collect();
        roots.sort_unstable();
        // Every retained prefix covers one disjoint interval in lexical order.
        // Nested and duplicate prefixes already belong to the previous interval.
        let mut descendants: Vec<String> = Vec::with_capacity(roots.len());
        for root in roots {
            if !descendants
                .last()
                .is_some_and(|previous| root.starts_with(previous))
            {
                descendants.push(root);
            }
        }
        Self { exact, descendants }
    }

    /// Check all requested names before choosing a destination or writing.
    /// The optimized descendant index drops redundant roots, so validate
    /// against the uncollapsed exact set (including explicit empty folders).
    pub(crate) fn ensure_complete<'b>(&self, entries: impl IntoIterator<Item = &'b crate::engine::Entry>) -> Result<(), String> {
        if self.exact.is_empty() { return Ok(()); }
        let mut missing: HashSet<&str> = self.exact.iter().map(|s| s.as_ref()).collect();
        for entry in entries {
            let name = normalized(&entry.name);
            missing.remove(name.as_ref());
            if entry.is_dir {
                let key = name.trim_end_matches('/');
                missing.remove(key);
                if !name.ends_with('/') { missing.remove(format!("{key}/").as_str()); }
            }
            // Include implicit directories, without allowing similarly named
            // siblings (e.g. "docs2/") to satisfy a request for "docs/".
            for (i, _) in name.match_indices('/') {
                missing.remove(&name[..i]);
                missing.remove(&name[..=i]);
            }
            if missing.is_empty() { return Ok(()); }
        }
        Err("selected archive entries were not found".into())
    }

    pub(crate) fn contains_entry(&self, entry: &crate::engine::Entry) -> bool {
        self.contains(&entry.name)
            || (entry.is_dir && !entry.name.ends_with(['/', '\\'])
                && self.contains(&format!("{}/", entry.name)))
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        if self.exact.is_empty() {
            return true;
        }
        let name = normalized(name);
        if self.exact.contains(name.as_ref()) {
            return true;
        }
        let previous = self
            .descendants
            .partition_point(|root| root.as_str() <= name.as_ref());
        previous > 0 && name.starts_with(&self.descendants[previous - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posix_current_directory_prefix_matches_children_in_either_direction() {
        for (selected, member) in [("src", r".\src\one.txt"), ("./src", "src/one.txt"), ("one.txt", "././one.txt")] {
            let names = [selected.to_owned()];
            assert!(Selection::new(&names).contains(member));
        }
        assert!(!Selection::new(&["src".to_owned()]).contains("./src2/one.txt"));
    }

    #[test]
    fn index_matches_original_exact_and_descendant_rules() {
        let paths = [
            "",
            "/",
            "a",
            "a/",
            "a//",
            "a/b",
            "a/b/c",
            "a/bc",
            "a-1",
            "a0",
            "A",
            "a\\b",
            "A/b",
            "a\\b/c/",
            "图像",
            "图像/一.png",
            "图像02",
        ];
        for first in paths {
            for second in paths {
                let names = [first.to_string(), second.to_string()];
                let selection = Selection::new(&names);
                for member in paths {
                    let path = member.replace('\\', "/");
                    let expected = names.iter().any(|name| {
                        let name = name.replace('\\', "/");
                        path == name
                            || path.starts_with(&format!("{}/", name.trim_end_matches('/')))
                    });
                    assert_eq!(selection.contains(member), expected, "{names:?} {member}");
                }
            }
        }
        assert!(Selection::new(&[]).contains("unrelated"));
    }
}
