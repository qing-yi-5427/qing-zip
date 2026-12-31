//! Logical archive paths. Nothing in this module traverses a source path or
//! uses a proposed archive member name to read from the host.
use crate::ui::leaf;
use std::collections::HashMap;

pub fn supported(format: &str) -> bool {
    matches!(
        format,
        "zip" | "7z" | "sfx" | "tar" | "tgz" | "tbz2" | "txz" | "tzst"
    )
}

pub fn valid(name: &str) -> bool {
    !name.contains('\\')
        && !name.ends_with('/')
        && name.split('/').count() <= 2
        && name
            .split('/')
            .all(|part| part.encode_utf16().count() <= 255)
        && qzip_core::extract::relative_path(name).is_ok()
}

pub fn with_parent(path: &str) -> Option<String> {
    let mut parts = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']);
    let member = parts.next()?;
    let parent = parts.next()?;
    let name = format!("{parent}/{member}");
    valid(&name).then_some(name)
}

/// Computed on a source or alias edit. Do not rebuild it while scrolling.
#[derive(Default)]
pub struct Projection {
    conflicts: Vec<bool>,
    pub count: usize,
    pub custom: usize,
}

impl Projection {
    pub fn new(sources: &[String], aliases: &[String]) -> Self {
        let mut members = HashMap::with_capacity(sources.len());
        let mut conflicts = vec![false; sources.len()];
        let mut custom = 0;
        for (i, path) in sources.iter().enumerate() {
            let name = if let Some(name) = aliases.get(i).filter(|n| !n.is_empty()) {
                custom += 1;
                name.as_str()
            } else {
                leaf(path)
            };
            if let Some(previous) = members.insert(name.to_lowercase(), i) {
                conflicts[previous] = true;
                conflicts[i] = true;
            }
        }
        if custom > 0 {
            // A virtual directory may not hide a selected root. Include
            // every affected child even if the root occurs last.
            for (name, &i) in &members {
                if let Some((parent, _)) = name.split_once('/')
                    && let Some(&other) = members.get(parent)
                {
                    conflicts[other] = true;
                    conflicts[i] = true;
                }
            }
        }
        let count = conflicts.iter().filter(|&&flag| flag).count();
        Self {
            conflicts,
            count,
            custom,
        }
    }

    pub fn conflict(&self, i: usize) -> bool {
        self.conflicts.get(i).copied().unwrap_or(false)
    }

    pub fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.conflicts
            .iter()
            .enumerate()
            .filter_map(|(index, &flag)| flag.then_some(index))
    }
}

/// Match the engine's positional input_aliases contract. An empty vector
/// preserves the original engine paths for archives without aliases.
pub(super) fn plan(
    sources: &[String],
    aliases: Vec<String>,
    format: &str,
) -> Result<Vec<String>, String> {
    if aliases.len() != sources.len() {
        return Err("来源与包内名称数量不一致。".into());
    }
    let names = Projection::new(sources, &aliases);
    if names.count != 0 {
        return Err(format!(
            "有 {} 个来源的包内路径冲突。请修改包内名称或选择分别压缩。",
            names.count
        ));
    }
    if names.custom == 0 {
        return Ok(Vec::new());
    }
    if !supported(format) {
        return Err("此格式不支持自定义包内名称。请还原名称、分别压缩或更换格式。".into());
    }
    sources
        .iter()
        .zip(aliases)
        .map(|(path, alias)| {
            let name = if alias.is_empty() {
                leaf(path).to_owned()
            } else {
                alias
            };
            if !valid(&name) {
                return Err("请输入有效的包内名称，可包含一层上级目录。".into());
            }
            Ok(name)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn strings(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn virtual_parent_conflicts_with_every_matching_root_and_child() {
        let paths = strings(&[r"C:\a\one", r"C:\b\two", "other", "root", "ROOT", "r", "p"]);
        let aliases = strings(&[
            "root/one",
            "ROOT/Two",
            "",
            "",
            "",
            "Root/two",
            "parent/item",
        ]);
        let p = Projection::new(&paths, &aliases);
        assert_eq!(p.indices().collect::<Vec<_>>(), [0, 1, 3, 4, 5]);
        assert_eq!((p.count, p.custom), (5, 4));
        assert!(plan(&paths, aliases, "zip").is_err());
    }

    #[test]
    fn parent_suggestion_and_plan_do_not_change_the_input_paths() {
        let paths = strings(&[r"C:\甲\说明.TXT", "D:/乙/说明.txt", "D:/乙/unique"]);
        let mut aliases = strings(&["", "", ""]);
        for i in Projection::new(&paths, &aliases).indices() {
            aliases[i] = with_parent(&paths[i]).unwrap();
        }
        assert_eq!(
            plan(&paths, aliases.clone(), "tgz").unwrap(),
            strings(&["甲/说明.TXT", "乙/说明.txt", "unique"])
        );
        for format in ["zipx", "wim", "iso", "lzh", "gzip"] {
            assert!(plan(&paths, aliases.clone(), format).is_err());
        }
        assert!(plan(&paths, aliases[..2].to_vec(), "zip").is_err());
        assert!(
            plan(&paths[..1], vec![String::new()], "zip")
                .unwrap()
                .is_empty()
        );
        assert!(with_parent(r"C:\one").is_none());
        assert_eq!(paths[0], r"C:\甲\说明.TXT");
    }

    #[test]
    fn single_parent_and_safe_windows_components_only() {
        for invalid in [
            "",
            ".",
            "..",
            "/a",
            "a/",
            "a/b/c",
            "a/..",
            "a/COM1.txt",
            "a./x",
            r"a\b",
            "a:b",
            "a//b",
            "a/invalid?",
            "a/\n",
            "a/ ",
            "NUL",
            "D:",
        ] {
            assert!(!valid(invalid), "{invalid:?}");
        }
        assert!(valid(&format!("图/{}x", "🍊".repeat(127))));
        assert!(!valid(&"🍊".repeat(128)));
    }
}
