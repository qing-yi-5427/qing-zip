//! Locate verified outputs of one transfer in its destination pane on explicit request.
//! Never interpret display captions or infer the name from the source.
use super::*;
use qing_model::LocalEntry;
use std::path::{Component, Path, Prefix};

#[derive(Clone)]
pub(in crate::files) struct Published {
    pub pane: usize,
    folder: String,
    files: Vec<(String, String)>,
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
            || value["copied_directories"] != 0
            || value["skipped"] != 0
            || value["moved"] != 0
        {
            return None;
        }
        let count = usize::try_from(value["copied"].as_u64()?).ok()?;
        if !(1..=file_workspace::MAX_LOCATE_FILES).contains(&count) {
            return None;
        }
        let mut files = Vec::with_capacity(count);
        let mut folder = None;
        let mut seen = std::collections::HashSet::new();
        for index in 0..count {
            let (path, revision) = if count == 1 {
                (
                    value["published_file"].as_str()?,
                    value["published_revision"].as_str()?,
                )
            } else {
                let batch = value["published_files"].as_array()?;
                if batch.len() != count {
                    return None;
                }
                (
                    batch[index]["path"].as_str()?,
                    batch[index]["revision"].as_str()?,
                )
            };
            let path = Path::new(path);
            let name = path.file_name()?.to_str()?;
            let parent = readable_path(path.parent()?.to_str()?);
            if !path.is_absolute()
                || name.contains(':')
                || !seen.insert(name)
                || revision.len() != 64
                || !revision.bytes().all(|c| c.is_ascii_hexdigit())
                || folder.get_or_insert_with(|| parent.clone()) != &parent
            {
                return None;
            }
            files.push((name.to_owned(), revision.to_owned()));
        }
        Some(Arc::new(Self {
            pane: 1usize.checked_sub(*source)?,
            folder: folder?,
            files,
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
        let paths: Vec<_> = self
            .files
            .iter()
            .map(|(name, _)| Path::new(b.path()).join(name))
            .collect();
        let checks: Vec<_> = paths
            .iter()
            .zip(&self.files)
            .map(|(path, (_, id))| (path.as_path(), id.as_str()))
            .collect();
        file_workspace::inspect_publications(&checks, |rows| {
            let mut entries = Vec::with_capacity(rows.len());
            for ((path, (name, _)), row) in paths.iter().zip(&self.files).zip(rows) {
                let path = path.to_str().ok_or(changed)?;
                let Some((size, revision)) = row else {
                    b.forget_unverified_output(path);
                    continue;
                };
                entries.push(LocalEntry {
                    name: name.clone(),
                    path: path.to_owned(),
                    size,
                    revision,
                    is_dir: false,
                    linked: false,
                });
            }
            if entries.len() != self.files.len() {
                return Err(changed);
            }
            b.reveal_outputs_while(&entries, current)
                .map_err(|_| "未能定位结果文件，请继续加载或刷新后核对。")
        })
        .unwrap_or(Err(changed))
    }
}
