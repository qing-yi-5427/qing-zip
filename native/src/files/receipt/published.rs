//! Locate one successful transfer in its destination pane on explicit request.
//! Never interpret display captions or infer the name from the source.
use super::*;
use qing_model::LocalEntry;
use std::path::{Component, Path, Prefix};

#[derive(Clone)]
pub(in crate::files) struct Published {
    pub pane: usize,
    folder: String,
    name: String,
    revision: String,
}

pub(super) fn readable_path(path: &str) -> String {
    match Path::new(path).components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::VerbatimDisk(_) => path[4..].to_owned(),
            Prefix::VerbatimUNC(..) => format!(r"\\{}", &path[8..]),
            _ => path.to_owned(),
        },
        _ => path.to_owned(),
    }
}

impl Published {
    pub(super) fn confirmed(
        intent: &Intent,
        label: &str,
        value: &serde_json::Value,
    ) -> Option<Arc<Self>> {
        let Intent::Transfer {
            source,
            moving: false,
            edited: None,
            ..
        } = intent
        else {
            return None;
        };
        if !matches!(label, "解压到另一侧" | "复制文件")
            || value["copied"] != 1
            || value["copied_directories"] != 0
            || value["skipped"] != 0
            || value["moved"] != 0
        {
            return None;
        }
        let path = Path::new(value["published_file"].as_str()?);
        let revision = value["published_revision"].as_str()?;
        let name = path.file_name()?.to_str()?;
        if !path.is_absolute()
            || name.contains(':')
            || revision.len() != 64
            || !revision.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return None;
        }
        Some(Arc::new(Self {
            pane: 1usize.checked_sub(*source)?,
            folder: readable_path(path.parent()?.to_str()?),
            name: name.to_owned(),
            revision: revision.to_owned(),
        }))
    }

    pub(in crate::files) fn in_folder(&self, path: &str) -> bool {
        workspace::same_directory(&self.folder, &readable_path(path))
    }

    pub(in crate::files) fn locate(
        &self,
        b: &mut LocalBrowser,
        current: impl Fn() -> bool,
    ) -> Result<(), &'static str> {
        let changed = "结果文件已更改或无法确认，未定位。请核对目标文件夹。";
        if !current() || !self.in_folder(b.path()) {
            return Err(changed);
        }
        let path = Path::new(b.path()).join(&self.name);
        let text = path.to_str().ok_or(changed)?;
        file_workspace::inspect_publication(&path, &self.revision, |size, revision| {
            let entry = LocalEntry {
                name: self.name.clone(),
                path: text.to_owned(),
                size,
                revision,
                is_dir: false,
                linked: false,
            };
            b.reveal_created_while(&entry, current)
                .map_err(|_| "未能定位结果文件，请继续加载或刷新后核对。")
        })
        .unwrap_or_else(|| {
            b.forget_unverified_output(text);
            Err(changed)
        })
    }
}
