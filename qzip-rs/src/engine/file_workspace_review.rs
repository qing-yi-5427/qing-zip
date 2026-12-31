//! A two-pane overwrite approves specific existing regular files. Missing names
//! are never approvals, even when a whole directory will be merged. No handle,
//! filesystem walk or archive decoder is kept alive while the user decides.
use super::*;

const CHANGED: &str = "目标位置已变化，请刷新后重新确认。";

pub enum ReviewSource<'a> {
    Local(&'a [String]),
    Archive(&'a archive_export::Source, &'a [Entry]),
}

#[derive(Debug, Eq, PartialEq)]
struct Version {
    fingerprint: [u8; 32],
    row: String,
}

fn version(path: &Path) -> Result<Version, String> {
    // Include file identity and ChangeTime, even for same-size saves which
    // restore the original LastWriteTime. Last access is deliberately ignored.
    let mut hash = Sha256::new();
    let meta = operation_preview::stamp(path, &mut hash)?;
    if !meta.is_file() {
        return Err(CHANGED.into());
    }
    Ok(Version {
        fingerprint: hash.finalize().into(),
        row: stamp::entry_revision(&meta),
    })
}

#[derive(Debug, Eq, PartialEq)]
pub struct ReviewedTargets {
    root: String,
    // All keys are relative to the pinned destination. Archive export may
    // canonicalize the root to a verbatim disk path before local publication.
    files: HashMap<String, Version>,
    merged: HashMap<String, String>,
}

impl ReviewedTargets {
    pub fn replacements(&self) -> usize {
        self.files.len()
    }

    pub fn merges(&self) -> usize {
        self.merged.len()
    }

    pub fn matches_listing<'a>(
        &self,
        revision: &str,
        loaded: impl Iterator<Item = &'a LocalEntry>,
    ) -> bool {
        if self.root != revision {
            return false;
        }
        if self.files.is_empty() && self.merged.is_empty() {
            return true;
        }
        // Compare *all* cached pages, independent of sort, filters or viewport.
        // Do not fetch missing pages: the projected names were probed directly.
        for entry in loaded {
            let key = entry.name.to_lowercase();
            if let Some(file) = self.files.get(&key) {
                if entry.is_dir || entry.linked || entry.revision != file.row {
                    return false;
                }
            } else if self.merged.contains_key(&key) && (!entry.is_dir || entry.linked) {
                return false;
            }
        }
        true
    }

    pub(super) fn recheck(
        &self,
        dest: &Path,
        guards: &mut CheckedDirectories,
        nodes: &[Source],
        ctl: &JobControl,
    ) -> Result<(), String> {
        let mut current = Inspector::new(dest, guards)?;
        for node in nodes {
            ctl.check()?;
            current.record(&node.relative, node.directory)?;
        }
        if &current.finish()? != self {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    pub(super) fn approved(&self, relative: &Path) -> Option<[u8; 32]> {
        self.files.get(&path_key(relative)).map(|v| v.fingerprint)
    }
}

/// Preserve the existing output proof. Add one last read of an approved old
/// target after the private copy and its permissions have been verified.
pub(in crate::engine) struct PublishProof<'a> {
    pub proof: &'a dyn crate::private_stage::LocalOutputProof,
    pub approved: Option<[u8; 32]>,
    pub control: &'a JobControl,
}

impl crate::private_stage::LocalOutputProof for PublishProof<'_> {
    fn ordinary_primary(&self) -> bool {
        self.proof.ordinary_primary()
    }
    fn verify(&self, file: &File) -> Result<Vec<u8>, String> {
        self.proof.verify(file)
    }
    fn before_publish(&self, target: &Path) -> Result<(), String> {
        self.proof.before_publish(target)?;
        if let Some(expected) = self.approved {
            self.control.check()?;
            let current =
                version(target).map_err(|e| format!("无法重新确认同名目标，已停止替换。{e}"))?;
            if current.fingerprint != expected {
                return Err(CHANGED.into());
            }
            self.control.check()?;
        }
        Ok(())
    }
}

struct Inspector<'a> {
    base: &'a Path,
    guards: &'a mut CheckedDirectories,
    missing: HashSet<String>,
    budget: usize,
    review: ReviewedTargets,
}

fn directory_version(path: &Path, guards: &mut CheckedDirectories) -> Result<String, String> {
    guards.check(path)?;
    let handle = &guards.held.get(path).ok_or("无法固定目标文件夹。")?.0;
    stamp::directory_revision(handle)
}

impl<'a> Inspector<'a> {
    fn new(base: &'a Path, guards: &'a mut CheckedDirectories) -> Result<Self, String> {
        let root = directory_version(base, guards)?;
        Ok(Self {
            base,
            guards,
            missing: HashSet::new(),
            budget: 0,
            review: ReviewedTargets {
                root,
                files: HashMap::new(),
                merged: HashMap::new(),
            },
        })
    }

    fn finish(self) -> Result<ReviewedTargets, String> {
        if directory_version(self.base, self.guards)? != self.review.root {
            return Err(CHANGED.into());
        }
        Ok(self.review)
    }

    fn present(&self, path: &Path, directory: bool) -> Result<bool, String> {
        match fs::symlink_metadata(path) {
            Ok(m) if m.file_attributes() & 0x400 != 0 => Err("不能替换链接。".into()),
            Ok(m) if m.is_dir() != directory => {
                Err("文件和文件夹同名，无法替换。请检查目标位置。".into())
            }
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(format!("无法检查同名目标。{e}")),
        }
    }

    /// Inspect a projected destination, including implicit archive parents.
    /// Returning false for a directory lets us prune a whole missing branch.
    fn record(&mut self, relative: &Path, directory: bool) -> Result<bool, String> {
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err("无效的目标项目名称。".into());
        }
        if relative.components().count() > 256 {
            return Err("文件夹层级过深".into());
        }
        let path = self.base.join(relative);
        self.budget = self
            .budget
            .checked_add(Source::pin_budget_bytes(&path, relative))
            .ok_or("目标清单资源预算溢出")?;
        if self.budget > MAX_PIN_BUDGET {
            return Err("目标项目及路径过多，请分批操作。".into());
        }
        let last_dir = if directory {
            relative
        } else {
            relative.parent().ok_or("缺少目标父目录")?
        };
        let mut dir = PathBuf::new();
        for part in last_dir.components() {
            dir.push(part);
            let key = path_key(&dir);
            if self.missing.contains(&key) {
                return Ok(false);
            }
            if self.review.merged.contains_key(&key) {
                continue;
            }
            let target = self.base.join(&dir);
            if !self.present(&target, true)? {
                self.missing.insert(key);
                return Ok(false);
            }
            let revision = directory_version(&target, self.guards)?;
            self.review.merged.insert(key, revision);
        }
        if !directory && self.present(&path, false)? {
            let old = self
                .review
                .files
                .insert(path_key(relative), version(&path)?);
            if old.is_some() {
                return Err("多个项目指向同一目标，请重新选择。".into());
            }
        }
        Ok(directory)
    }

    fn local(
        &mut self,
        sources: &mut CheckedDirectories,
        item: &Path,
        relative: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), String> {
        if cancelled() {
            return Err("已取消核对。".into());
        }
        let meta = fs::symlink_metadata(item).map_err(|e| e.to_string())?;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("不能复制或移动链接。".into());
        }
        if !self.record(relative, meta.is_dir())? {
            return Ok(());
        }
        sources.check(item)?;
        if !sources.held.contains_key(item) {
            return Err("无法固定来源文件夹。".into());
        }
        // Bound memory by directory depth, even in a single very wide folder.
        for child in fs::read_dir(item).map_err(|e| e.to_string())? {
            let child = child.map_err(|e| e.to_string())?;
            self.local(
                sources,
                &child.path(),
                &relative.join(child.file_name()),
                cancelled,
            )?;
        }
        Ok(())
    }
}

pub fn review_targets(
    destination: &str,
    source: ReviewSource<'_>,
    cancelled: &impl Fn() -> bool,
) -> Result<ReviewedTargets, String> {
    let check = || {
        if cancelled() {
            Err("已取消核对。")
        } else {
            Ok(())
        }
    };
    check()?;
    let dest = local_path(destination)?;
    let mut guards = CheckedDirectories::default();
    let mut inspector = Inspector::new(&dest, &mut guards)?;
    match source {
        ReviewSource::Local(paths) => {
            let mut sources = CheckedDirectories::default();
            for input in paths {
                check()?;
                let path = local_path(input)?;
                let leaf = path.file_name().ok_or("请选择源项目。")?;
                sources.check(&path)?;
                inspector.local(&mut sources, &path, Path::new(leaf), cancelled)?;
            }
        }
        ReviewSource::Archive(source, entries) => {
            let folder = source.folder.replace('\\', "/");
            // The browser sends direct roots and a canonical trailing slash
            // for *all* selected folders, including implicit ones. A file-only
            // selection does not need a scan of the full archive index.
            let mut merged = HashSet::new();
            for selected in &source.selected {
                check()?;
                let name = selected.replace('\\', "/");
                let leaf = name
                    .trim_end_matches('/')
                    .strip_prefix(&folder)
                    .filter(|s| !s.is_empty() && !s.contains('/'))
                    .ok_or("只能复制当前源目录直接显示的项目。")?;
                if inspector.record(&validate_name(leaf)?, name.ends_with('/'))? {
                    merged.insert(leaf.to_owned());
                }
            }
            if !merged.is_empty() {
                for entry in entries {
                    check()?;
                    let name = if entry.name.contains('\\') {
                        std::borrow::Cow::Owned(entry.name.replace('\\', "/"))
                    } else {
                        std::borrow::Cow::Borrowed(entry.name.as_str())
                    };
                    let Some(relative) = name.trim_end_matches('/').strip_prefix(&folder) else {
                        continue;
                    };
                    if let Some((root, _)) = relative.split_once('/') {
                        if merged.contains(root) {
                            inspector.record(&validate_name(relative)?, entry.is_dir)?;
                        }
                    }
                }
            }
        }
    }
    check()?;
    inspector.finish()
}

#[cfg(test)]
#[path = "file_workspace_review_tests.rs"]
mod tests;
