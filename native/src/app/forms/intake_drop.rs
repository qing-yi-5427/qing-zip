//! Keep Explorer drops tied to the element under the pointer at release.
//! GPUI chooses the innermost hitbox, consumes the drag once, and clears its
//! drag-over style on exit. Pasting retains its separate keyboard behavior.
use super::*;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Component, PathBuf, Prefix},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum DropZone {
    Surface,
    Intake(u64),
    Open,
    Pack,
    Sources(u64),
    Input(u64, Key, Input),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Input {
    File,
    Folder,
    NewParent,
}

impl DropZone {
    pub(super) fn field(id: u64, key: Key, picker: Option<Picker>) -> Option<Self> {
        let input = match (key, picker) {
            ("path", Some(Picker::File)) => Input::File,
            ("dest", Some(Picker::Destination)) | ("directory", Some(Picker::Directory)) => {
                Input::Folder
            }
            ("dest", Some(Picker::NewParent)) => Input::NewParent,
            _ => return None,
        };
        Some(Self::Input(id, key, input))
    }

    pub(in crate::app) fn bind<T: InteractiveElement>(
        self,
        element: T,
        color: Hsla,
        cx: &mut Context<Work>,
    ) -> T {
        element
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(color))
            .on_drop(cx.listener(move |view, items: &ExternalPaths, w, cx| {
                view.external_drop(self, items, w, cx);
            }))
    }
}

// A replacement character manufactured by a lossy conversion can name a
// different user file. Reject a malformed group as a unit. Do not query the
// filesystem in GPUI; the engine will independently validate the real inputs.
fn read_paths(paths: &[PathBuf]) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    let mut result = Vec::with_capacity(paths.len());
    for path in paths {
        let name = path
            .to_str()
            .filter(|name| {
                !name.chars().any(char::is_control)
                    && !name.contains('"')
                    && path.is_absolute()
                    && matches!(path.components().next(), Some(Component::Prefix(p))
                    if matches!(p.kind(), Prefix::Disk(_) | Prefix::UNC(_, _)))
            })
            .ok_or("路径含无效字符或不完整，未添加这批文件。")?;
        if seen.insert(name) {
            result.push(name.to_owned());
        }
    }
    Ok(result)
}

impl Work {
    pub(crate) fn paste(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.as_ref().is_some_and(|f| f.busy) || self.drag.active() {
            self.notify("请等待当前操作结束后再粘贴。", cx);
            return;
        }
        let read = clipboard::file_reader(self.hwnd, cx);
        if self.form.is_some() {
            self.dialog_task(w, cx, read, Self::paste_paths);
        } else {
            let owner = (self.page, self.tab().map(Tab::target));
            self.background(w, cx, read, move |view, files, w, cx| {
                if view.form.is_none() && owner == (view.page, view.tab().map(Tab::target)) {
                    view.paste_paths(files, w, cx);
                }
            });
        }
    }

    fn paste_paths(&mut self, files: Vec<String>, w: &mut Window, cx: &mut Context<Self>) {
        if !files.is_empty() {
            self.dropped(files, w, cx);
            return;
        }
        let text = clipboard::read_text(cx).unwrap_or_default();
        let paths = text
            .lines()
            .map(entered_path)
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect::<Vec<_>>();
        match read_paths(&paths) {
            Ok(paths) if !paths.is_empty() => self.dropped(paths, w, cx),
            Ok(_) => self.error("剪贴板里没有文件或完整路径。", cx),
            Err(error) => self.error(error, cx),
        }
    }

    pub(in crate::app) fn external_drop(
        &mut self,
        target: DropZone,
        files: &ExternalPaths,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // GPUI consumes the matching hitbox even if a listener declines
        // its contents. Tell OLE explicitly when admission failed. Never
        // wait for a filesystem check or an archive listing on the STA.
        if self.closing || self.writing() || self.drag.active() {
            w.prevent_default();
            return;
        }
        if self.form.as_ref().is_some_and(|f| f.busy) {
            w.prevent_default();
            self.announce_form("正在处理，未添加这批文件。请稍后再拖入。", cx);
            return;
        }
        let paths = match read_paths(files.paths()) {
            Ok(paths) if paths.is_empty() => return w.prevent_default(),
            Ok(paths) => paths,
            Err(e) => {
                w.prevent_default();
                return self.error(e, cx);
            }
        };
        let active = self.form.as_ref().map(|f| f.id);
        self.popup = None;
        self.panel_return = None;
        let admitted = match target {
            DropZone::Intake(id)
                if Some(id) == active && self.form.as_ref().is_some_and(Form::intake_review) =>
            {
                self.intake(paths, w, cx);
                Ok(())
            }
            DropZone::Surface if active.is_none() && !self.shell => {
                self.dropped(paths, w, cx);
                Ok(())
            }
            DropZone::Open if active.is_none() => {
                self.enqueue(paths, w, cx);
                Ok(())
            }
            DropZone::Pack if active.is_none() => self.dropped_sources(paths, false, w, cx),
            DropZone::Sources(id)
                if self
                    .form
                    .as_ref()
                    .is_some_and(|f| f.id == id && f.source_list()) =>
            {
                self.add_sources(paths, w, cx);
                Ok(())
            }
            DropZone::Input(id, key, kind) if Some(id) == active => {
                self.drop_input(paths, key, kind, w, cx)
            }
            _ if active.is_some() => Err("请拖到来源列表或对应的路径栏。".into()),
            _ => return w.prevent_default(),
        };
        if let Err(error) = admitted {
            w.prevent_default();
            self.error(error, cx);
        }
    }

    pub(super) fn drop_input(
        &mut self,
        mut paths: Vec<String>,
        key: Key,
        kind: Input,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if paths.len() != 1 {
            return Err("此处一次只能放入一个文件或目录。".into());
        }
        let path = paths.pop().unwrap();
        self.dialog_task(
            w,
            cx,
            move || {
                let file = kind == Input::File;
                qzip_core::engine::canonical_input_path(Path::new(&path), !file).map_err(|_| {
                    if file {
                        "请拖入可访问的普通文件。"
                    } else {
                        "请拖入可访问的文件夹。"
                    }
                    .to_owned()
                })?;
                Ok(path)
            },
            move |view, path, w, cx| {
                if kind == Input::NewParent {
                    view.choose_recovery_parent(&path, cx);
                } else if let Some(form) = view.form.as_mut() {
                    form.set(key, path, cx);
                    view.field_changed(key, w, cx);
                }
            },
        );
        Ok(())
    }
}

// UniformList queries a few visible rows plus overscan. Keep one metadata
// request in flight per form and a bounded path cache, never a tree scan.
const MAX_ICONS: usize = 128;

#[derive(Default)]
pub(super) struct SourceIcons {
    folders: HashMap<String, bool>,
    busy: bool,
    generation: u64,
}
impl SourceIcons {
    pub(super) fn directory(&self, path: &str) -> bool {
        self.folders.get(path).copied().unwrap_or(false)
    }
    pub(super) fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.folders.clear();
    }
    fn missing(&self, paths: &[String]) -> Vec<String> {
        if self.busy {
            return Vec::new();
        }
        paths
            .iter()
            .filter(|p| !self.folders.contains_key(p.as_str()))
            .take(MAX_ICONS)
            .cloned()
            .collect()
    }
    fn apply(&mut self, paths: Vec<String>, kinds: Vec<&str>) {
        if self.folders.len() + paths.len() > MAX_ICONS {
            self.folders.clear();
        }
        self.busy = false;
        for (i, path) in paths.into_iter().enumerate() {
            self.folders
                .insert(path, kinds.get(i) == Some(&"directory"));
        }
    }
}

impl Work {
    pub(super) fn source_icons(&mut self, id: u64, range: Range<usize>, cx: &mut Context<Self>) {
        let Some(f) = self.form.as_mut().filter(|f| f.id == id) else {
            return;
        };
        let Some(visible) = f.sources.get(range) else {
            return;
        };
        let paths = f.source_icons.missing(visible);
        if paths.is_empty() {
            return;
        }
        f.source_icons.busy = true;
        let generation = f.source_icons.generation;
        let task = cx.background_executor().spawn(async move {
            let kinds = desktop::home_intake::source_kinds(paths.clone()).unwrap_or_default();
            (paths, kinds)
        });
        cx.spawn(async move |this, cx| {
            let (paths, kinds) = task.await;
            let _ = this.update(cx, |v, cx| {
                if let Some(f) = v.form.as_mut().and_then(|f| f.find_mut(id)) {
                    if f.source_icons.generation == generation {
                        f.source_icons.apply(paths, kinds);
                    } else {
                        f.source_icons.busy = false;
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{DropZone, Input, MAX_ICONS, PathBuf, Picker, SourceIcons, read_paths};

    #[test]
    fn the_picker_defines_the_drop_target() {
        assert_eq!(
            DropZone::field(1, "dest", Some(Picker::Destination)),
            Some(DropZone::Input(1, "dest", Input::Folder))
        );
        assert_eq!(
            DropZone::field(1, "directory", Some(Picker::Directory)),
            Some(DropZone::Input(1, "directory", Input::Folder))
        );
        assert_eq!(
            DropZone::field(2, "dest", Some(Picker::NewParent)),
            Some(DropZone::Input(2, "dest", Input::NewParent))
        );
        assert_eq!(
            DropZone::field(3, "path", Some(Picker::File)),
            Some(DropZone::Input(3, "path", Input::File))
        );
        for (key, picker) in [
            ("password", Some(Picker::Vault)),
            ("dest", Some(Picker::Combined)),
            ("filename", Some(Picker::Archive)),
            ("filename", Some(Picker::Copy)),
            ("editor", Some(Picker::Editor)),
            ("dest", Some(Picker::Repair)),
            ("folder", None),
        ] {
            assert!(DropZone::field(1, key, picker).is_none());
        }
    }

    #[test]
    fn malformed_group_never_becomes_a_prefix_or_a_lossy_path() {
        use std::{ffi::OsString, os::windows::ffi::OsStringExt};
        let first = PathBuf::from(r"C:\资料\第一项.txt");
        let second = PathBuf::from(r"D:\其他\Folder");
        let items = [first.clone(), second.clone(), first.clone()];
        assert_eq!(
            read_paths(&items).unwrap(),
            [first.to_str().unwrap(), second.to_str().unwrap()]
        );
        for invalid in [
            PathBuf::from("C:\\other\nfile"),
            PathBuf::from("relative.txt"),
            PathBuf::from(OsString::from_wide(&[67, 58, 92, 0xd800])),
        ] {
            assert!(read_paths(&[first.clone(), invalid]).is_err());
        }
    }

    #[test]
    fn metadata_uses_at_most_one_visible_batch_and_a_bounded_cache() {
        let mut icons = SourceIcons::default();
        let paths = (0..MAX_ICONS + 20)
            .map(|index| format!("item-{index}"))
            .collect::<Vec<_>>();
        let first = icons.missing(&paths);
        assert_eq!(first.len(), MAX_ICONS);
        icons.busy = true;
        assert!(icons.missing(&paths).is_empty());
        icons.apply(first, vec!["directory", "file", "unknown"]);
        assert!(icons.directory(&paths[0]));
        assert!(!icons.directory(&paths[1]));
        assert!(!icons.directory(&paths[2]));
        assert_eq!(icons.missing(&paths), paths[MAX_ICONS..]);
        icons.apply(icons.missing(&paths), vec![]);
        assert!(icons.folders.len() <= MAX_ICONS);
        icons.reset();
        assert!(icons.folders.is_empty());
    }
}
