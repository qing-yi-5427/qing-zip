//! Compact locations for the source rows. Disambiguate only colliding
//! members. The full source path remains available in the hover hint.
use super::{leaf, names, parent};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Locations(HashMap<usize, String>);

impl Locations {
    pub fn new(sources: &[String], names: &names::Projection) -> Self {
        if names.count == 0 {
            return Self::default();
        }
        let folders = names
            .indices()
            .map(|i| (i, parent(&sources[i])))
            .collect::<Vec<_>>();
        let mut counts = HashMap::<String, usize>::new();
        for (_, folder) in &folders {
            for suffix in suffixes(folder) {
                *counts.entry(key(suffix)).or_default() += 1;
            }
        }
        let mut labels = HashMap::new();
        for (i, folder) in &folders {
            if let Some(suffix) = suffixes(folder).find(|s| counts[&key(s)] == 1)
                && suffix != leaf(folder)
            {
                labels.insert(*i, suffix.to_owned());
            }
        }
        Self(labels)
    }

    pub fn display(&self, i: usize, path: &str, alias: &str) -> String {
        let folder = parent(path);
        let location = self.0.get(&i).map_or_else(|| leaf(&folder), String::as_str);
        if leaf(alias) != leaf(path) {
            format!("{}  ·  {location}", leaf(path))
        } else if alias
            .split_once('/')
            .is_some_and(|(dir, _)| dir == location)
        {
            String::new()
        } else {
            location.to_owned()
        }
    }
}

fn suffixes(folder: &str) -> impl Iterator<Item = &str> {
    folder
        .rmatch_indices(['/', '\\'])
        .map(|(i, _)| &folder[i + 1..])
        .filter(|s| !s.is_empty())
        .chain(std::iter::once(folder))
}

fn key(suffix: &str) -> String {
    suffix.replace('/', "\\").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_parent_names_keep_the_shortest_distinct_suffix() {
        let paths = [
            r"C:\shared\甲\周报\a.txt",
            r"C:\shared\乙\周报\a.txt",
            r"C:\shared\丙\a.txt",
            r"C:\shared\丙\b.txt",
        ]
        .map(String::from);
        let names = names::Projection::new(&paths, &[]);
        let places = Locations::new(&paths, &names);
        assert_eq!(places.display(0, &paths[0], "a.txt"), r"甲\周报");
        assert_eq!(places.display(1, &paths[1], "a.txt"), r"乙\周报");
        assert_eq!(places.display(2, &paths[2], "a.txt"), "丙");
        assert_eq!(places.display(3, &paths[3], "detail.txt"), "b.txt  ·  丙");
        assert_eq!(places.display(3, &paths[3], "丙/b.txt"), "");
    }
}
