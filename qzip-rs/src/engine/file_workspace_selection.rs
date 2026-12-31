//! Cover each selected tree without holding handles across a dialog.
//! Directory timestamps alone cannot detect edits to existing children.
use super::*;

const CHANGED: &str = "所选来源已变化或无法核对，未执行操作。请刷新后重新选择。";

#[derive(Debug)]
pub struct ReviewedSelection(Vec<Tree>);
type Fingerprint = [u8; 32];

#[derive(Debug)]
struct Tree {
    root: Fingerprint,
    descendants: Vec<Fingerprint>,
}

fn fingerprint(path: &Path, file: &File) -> Result<(Fingerprint, bool), String> {
    let mut hash = Sha256::new();
    hash.update(path.as_os_str().as_encoded_bytes());
    let meta = operation_preview::stamp_open(path, file, &mut hash)?;
    Ok((hash.finalize().into(), meta.is_dir()))
}

fn inspect(
    path: &Path,
    depth: usize,
    children: &mut Vec<Fingerprint>,
    budget: &mut usize,
    cancelled: &impl Fn() -> bool,
) -> Result<Fingerprint, String> {
    if cancelled() {
        return Err("已取消核对。".into());
    }
    if depth > 256 {
        return Err("文件夹层级过深".into());
    }
    *budget = budget
        .checked_sub(std::mem::size_of::<Fingerprint>())
        .ok_or("所选文件夹包含过多项目，请分批传送。")?;
    // Pin the directory through enumeration and reject reparse points before descent.
    let file = File::options()
        .access_mode(0x80)
        .share_mode(3)
        .custom_flags(0x02200000)
        .open(path)
        .map_err(|e| format!("{}：{e}", path.display()))?;
    let (id, directory) = fingerprint(path, &file)?;
    if directory {
        for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
            let child = entry.map_err(|e| e.to_string())?.path();
            let version = inspect(&child, depth + 1, children, budget, cancelled)?;
            children.push(version);
        }
    }
    Ok(id)
}

impl ReviewedSelection {
    pub fn capture(inputs: &[String], cancelled: impl Fn() -> bool) -> Result<Self, String> {
        let mut parents = CheckedDirectories::default();
        let mut roots = Vec::with_capacity(inputs.len());
        let mut budget = MAX_PIN_BUDGET;
        for input in inputs {
            if cancelled() {
                return Err("已取消核对。".into());
            }
            let path = local_path(input)?;
            parents.check(path.parent().ok_or("缺少源父目录")?)?;
            let mut descendants = Vec::new();
            let root = inspect(&path, 1, &mut descendants, &mut budget, &cancelled)?;
            descendants.sort_unstable();
            roots.push(Tree { root, descendants });
        }
        Ok(Self(roots))
    }

    pub(in crate::engine) fn check_count(&self, count: usize) -> Result<(), String> {
        if count == 0 || self.0.len() != count {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    pub(in crate::engine) fn begin(&self, index: usize) -> Result<SelectionCheck<'_>, String> {
        let expected = self.0.get(index).ok_or(CHANGED)?;
        Ok(SelectionCheck {
            expected,
            root_seen: false,
            seen: vec![false; expected.descendants.len()],
        })
    }
}

// Selection order is fixed. Descendant order may vary between enumerations.
// Match every path and revision exactly once, including empty directories.
pub(in crate::engine) struct SelectionCheck<'a> {
    expected: &'a Tree,
    root_seen: bool,
    seen: Vec<bool>,
}
impl SelectionCheck<'_> {
    pub(in crate::engine) fn visit(&mut self, path: &Path, file: &File) -> Result<(), String> {
        let (actual, _) = fingerprint(path, file).map_err(|_| CHANGED)?;
        if !self.root_seen {
            if actual != self.expected.root {
                return Err(CHANGED.into());
            }
            self.root_seen = true;
        } else {
            let i = self
                .expected
                .descendants
                .binary_search(&actual)
                .map_err(|_| CHANGED)?;
            if std::mem::replace(&mut self.seen[i], true) {
                return Err(CHANGED.into());
            }
        }
        Ok(())
    }

    pub(in crate::engine) fn finish(self) -> Result<(), String> {
        if !self.root_seen || self.seen.contains(&false) {
            return Err(CHANGED.into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn confirmation_covers_every_selected_root_before_copy_or_archive_staging() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("empty");
    fs::create_dir(&dest).unwrap();
    let archive = tmp.path().join("target.zip");
    // Preparation receives its listing directly. No encoder or move cleanup.
    fs::write(&archive, b"placeholder").unwrap();
    let a = tmp.path().join("a.txt");
    let b = tmp.path().join("b.txt");
    fs::write(&a, b"first").unwrap();
    fs::write(&b, b"second").unwrap();
    let inputs = [a.display().to_string(), b.display().to_string()];
    assert!(ReviewedSelection::capture(&inputs, || true).is_err());
    let roots = ReviewedSelection::capture(&inputs, || false).unwrap();
    assert!(roots.check_count(1).is_err());
    assert!(
        roots
            .begin(0)
            .unwrap()
            .visit(&b, &File::open(&b).unwrap())
            .is_err()
    );
    let options = EngineOptions {
        reviewed_local_inputs: Some(Arc::new(roots)),
        ..Default::default()
    };
    assert!(
        serde_json::to_value(&options)
            .unwrap()
            .get("reviewed_local_inputs")
            .is_none()
    );
    let prepare = || archive_add::prepare(&archive, &inputs, "", &options, &[]);
    drop(prepare().unwrap());
    // Leave the original object alive and preserve all visible file details.
    let original = tmp.path().join("previous");
    fs::rename(&b, &original).unwrap();
    fs::write(&b, b"second").unwrap();
    let time = fs::metadata(&original).unwrap().modified().unwrap();
    File::options()
        .write(true)
        .open(&b)
        .unwrap()
        .set_modified(time)
        .unwrap();
    assert_eq!(fs::metadata(&b).unwrap().modified().unwrap(), time);
    assert_eq!(prepare().err().as_deref(), Some(CHANGED));
    assert_eq!(
        archive_add::prepare_move(&archive, &inputs, "", &options, &[])
            .err()
            .as_deref(),
        Some(CHANGED)
    );
    assert_eq!(
        transfer(&inputs, dest.to_str().unwrap(), false, &options)
            .err()
            .as_deref(),
        Some(CHANGED)
    );
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    assert_eq!(fs::read(&archive).unwrap(), b"placeholder");
    assert_eq!(fs::read(&a).unwrap(), b"first");
    assert_eq!(fs::read(&b).unwrap(), fs::read(original).unwrap());
}

#[cfg(test)]
#[test]
fn confirmed_tree_matches_each_child_once_and_checks_nested_rewrites() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("资料");
    let sub = root.join("sub");
    let file = sub.join("story.txt");
    let empty = root.join("empty");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir(&empty).unwrap();
    fs::write(&file, b"before").unwrap();
    let inputs = [root.display().to_string()];
    let polls = std::cell::Cell::new(0);
    assert!(
        ReviewedSelection::capture(&inputs, || {
            polls.set(polls.get() + 1);
            polls.get() == 3
        })
        .is_err()
    );
    let selection = ReviewedSelection::capture(&inputs, || false).unwrap();
    let verify = |paths: &[&Path]| -> Result<(), String> {
        let mut check = selection.begin(0)?;
        for path in paths {
            let pin = File::options()
                .read(true)
                .share_mode(1)
                .custom_flags(0x02200000)
                .open(path)
                .unwrap();
            check.visit(path, &pin)?;
        }
        check.finish()
    };
    verify(&[&root, &empty, &sub, &file]).unwrap();
    verify(&[&root, &sub, &file, &empty]).unwrap();
    assert!(verify(&[&root, &sub, &file]).is_err());
    assert!(verify(&[&root, &sub, &file, &file]).is_err());

    let old_time = fs::metadata(&file).unwrap().modified().unwrap();
    fs::write(&file, b"edited").unwrap();
    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(old_time)
        .unwrap();
    assert_eq!(verify(&[&root, &sub, &file, &empty]).unwrap_err(), CHANGED);
    let opts = EngineOptions {
        reviewed_local_inputs: Some(Arc::new(selection)),
        ..Default::default()
    };
    let dest = tmp.path().join("received");
    fs::create_dir(&dest).unwrap();
    let archive = tmp.path().join("target.zip");
    fs::write(&archive, b"unchanged").unwrap();
    assert_eq!(
        transfer(&inputs, dest.to_str().unwrap(), false, &opts)
            .err()
            .as_deref(),
        Some(CHANGED)
    );
    assert_eq!(
        archive_add::prepare(&archive, &inputs, "", &opts, &[])
            .err()
            .as_deref(),
        Some(CHANGED)
    );
    assert!(fs::read_dir(dest).unwrap().next().is_none());
    assert_eq!(fs::read(archive).unwrap(), b"unchanged");
    assert_eq!(fs::read(file).unwrap(), b"edited");
}
