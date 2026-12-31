//! Pure selection model. Only explicit edits survive a refresh. A changed
//! registration is never inferred from the currently selected Windows default.
use qing_desktop::associations::{AssociationStatus, settings};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(super) struct Format {
    pub code: String,
    pub common: bool,
    pub status: Option<AssociationStatus>,
    pub selected: bool,
}

impl Format {
    pub fn registered(&self) -> Option<bool> {
        self.status.as_ref().map(|s| s.registered)
    }
    pub fn changed(&self) -> bool {
        self.registered().is_some_and(|s| s != self.selected)
    }
    pub fn default_app(&self) -> &'static str {
        match self.status.as_ref() {
            None => "未读取",
            Some(s) if s.is_default => "qing-zip",
            Some(s) if s.current_progid.is_some() => "其他应用",
            _ => "未设置",
        }
    }
}

pub(super) struct Selection {
    pub revision: Option<settings::AssociationRevision>,
    pub previous_copy: Option<String>,
    pub previous: Vec<String>,
    pub next: Vec<String>,
    pub additions: Vec<String>,
    pub removals: Vec<String>,
    pub repair: bool,
}

pub(super) struct Catalog {
    pub revision: Option<settings::AssociationRevision>,
    pub previous_copy: Option<String>,
    pub rows: Vec<Format>,
    pub filtered: Vec<usize>,
    query: String,
}

impl Default for Catalog {
    fn default() -> Self {
        let rows = settings::formats()
            .map(|(code, common)| Format {
                code: code.into(),
                common,
                status: None,
                selected: false,
            })
            .collect::<Vec<_>>();
        Self {
            revision: None,
            previous_copy: None,
            filtered: (0..rows.len()).collect(),
            rows,
            query: String::new(),
        }
    }
}

impl Catalog {
    pub fn replace(&mut self, items: Vec<AssociationStatus>, preserve: bool) {
        let draft = self
            .rows
            .iter()
            .filter(|r| preserve && r.changed())
            .map(|r| (r.code.clone(), r.selected))
            .collect::<BTreeMap<_, _>>();
        self.rows = items
            .into_iter()
            .map(|item| {
                let selected = draft
                    .get(&item.extension)
                    .copied()
                    .unwrap_or(item.registered);
                Format {
                    code: item.extension.clone(),
                    common: item.common,
                    status: Some(item),
                    selected,
                }
            })
            .collect();
        self.refilter();
    }
    fn refilter(&mut self) {
        self.filtered = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, item)| item.code.contains(&self.query).then_some(i))
            .collect();
    }
    pub fn search(&mut self, query: &str) {
        self.query = query.trim().to_ascii_lowercase();
        self.refilter();
    }
    pub fn loaded(&self) -> bool {
        !self.rows.is_empty() && self.rows.iter().all(|r| r.status.is_some())
    }
    pub fn dirty(&self) -> usize {
        self.rows.iter().filter(|r| r.changed()).count()
    }
    pub fn count(&self) -> usize {
        self.rows.iter().filter(|r| r.selected).count()
    }
    pub fn common(&mut self) {
        for item in &mut self.rows {
            if item.common && item.status.is_some() {
                item.selected = true;
            }
        }
    }
    pub fn toggle(&mut self, i: usize) {
        if let Some(item) = self.rows.get_mut(i).filter(|r| r.status.is_some()) {
            item.selected = !item.selected;
        }
    }
    pub fn revert(&mut self) {
        for item in &mut self.rows {
            item.selected = item.registered().unwrap_or_default();
        }
    }
    pub fn review(&self, repair: bool) -> Result<Selection, String> {
        if !self.loaded() {
            return Err("请先读取 Windows 的文件关联状态。".into());
        }
        let previous = self
            .rows
            .iter()
            .filter(|r| r.registered() == Some(true))
            .map(|r| r.code.clone())
            .collect::<BTreeSet<_>>();
        let next = self
            .rows
            .iter()
            .filter(|r| r.selected)
            .map(|r| r.code.clone())
            .collect::<BTreeSet<_>>();
        if repair && (previous.is_empty() || previous != next) {
            return Err("修复前请先保存或撤销更改。".into());
        }
        if !repair && previous == next {
            return Err("尚未更改任何格式。".into());
        }
        if self.previous_copy.is_some() && next.is_empty() {
            return Err("请用原来的程序移除它的打开方式。".into());
        }
        Ok(Selection {
            revision: self.revision.clone(),
            previous_copy: self.previous_copy.clone(),
            additions: next.difference(&previous).cloned().collect(),
            removals: previous.difference(&next).cloned().collect(),
            previous: previous.into_iter().collect(),
            next: next.into_iter().collect(),
            repair,
        })
    }
}

/// The picker selects a file, never a shell command or argument list.
/// File existence is checked on the worker, and again at actual launch.
pub(super) fn editor_path(path: &str) -> bool {
    let file = Path::new(path);
    path.is_empty()
        || (!path.contains(['"', '\0', '\r', '\n'])
            && file.is_absolute()
            && file
                .extension()
                .is_some_and(|v| v.eq_ignore_ascii_case("exe")))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn states(registered: &[&str]) -> Vec<AssociationStatus> {
        [".zip", ".7z", ".iso"]
            .into_iter()
            .map(|code| AssociationStatus {
                extension: code.into(),
                common: code != ".iso",
                registered: registered.contains(&code),
                is_default: code == ".7z",
                current_progid: Some("OpenArchive.Archive".into()),
            })
            .collect()
    }
    #[test]
    fn no_registration_is_inferred_from_static_metadata() {
        let mut c = Catalog::default();
        c.common();
        c.toggle(0);
        assert!(!c.loaded());
        assert_eq!(c.count(), 0);
        assert!(c.rows.iter().all(|f| f.registered().is_none()));
        assert!(c.review(false).is_err() && c.review(true).is_err());
    }
    #[test]
    fn refresh_carries_only_explicit_edits_by_extension() {
        let mut c = Catalog::default();
        c.replace(states(&[".zip"]), true);
        assert_eq!(c.rows[1].default_app(), "qing-zip");
        assert!(!c.rows[1].selected);
        c.toggle(0);
        c.toggle(1);
        let mut updated = states(&[".zip", ".iso"]);
        updated.reverse();
        c.replace(updated, true);
        assert!(c.rows[0].selected);
        assert_eq!(c.dirty(), 2);
        let delta = c.review(false).unwrap();
        assert_eq!(delta.additions, [".7z"]);
        assert_eq!(delta.removals, [".zip"]);
        assert_eq!(delta.next, [".7z", ".iso"]);
        assert!(c.review(true).is_err());
        c.revert();
        assert_eq!(c.dirty(), 0);
        let repair = c.review(true).unwrap();
        assert_eq!(repair.previous, repair.next);
        assert_eq!(repair.next, [".iso", ".zip"]);
    }
    #[test]
    fn filtered_selection_preserves_hidden_formats_and_global_review() {
        let mut c = Catalog::default();
        c.replace(states(&[".iso"]), false);
        c.search(" .ZIP ");
        assert_eq!(c.filtered, [0]);
        c.common();
        assert_eq!(c.review(false).unwrap().next, [".7z", ".iso", ".zip"]);
        c.search("gz");
        assert!(c.filtered.is_empty());
        c.revert();
        assert_eq!(c.count(), 1);
        c.replace(states(&[]), false);
        assert!(c.review(true).is_err());
    }
    #[test]
    fn editor_selection_accepts_only_notepad_or_an_executable_path() {
        assert!(editor_path(""));
        assert!(editor_path(r"C:\Program Files\编辑器\editor.EXE"));
        for bad in [
            r"editor.exe",
            r"C:\script.cmd",
            r"C:\a.exe --open",
            r#""C:\editor.exe""#,
            "C:\\app.exe\n",
        ] {
            assert!(!editor_path(bad));
        }
    }

    #[test]
    fn another_copy_requires_explicit_transfer_and_survives_clear() {
        let mut c = Catalog {
            previous_copy: Some(r"D:\Tools\qing-zip.exe".into()),
            ..Default::default()
        };
        c.replace(states(&[".zip"]), false);
        let zip = c.rows.iter().position(|row| row.code == ".zip").unwrap();
        c.toggle(zip);
        assert!(c.review(false).is_err());
        c.revert();
        let transfer = c.review(true).unwrap();
        assert_eq!(transfer.previous_copy, c.previous_copy);
    }
}
