//! Discover retained deep-extraction copies after restart. No passwords, source
//! names or per-member names in the index. A folder name or note alone never
//! authorizes cleanup. Older folders are visible but cannot be recycled here.
use super::{directory_identity, no_links, validate_transaction_root};
use crate::engine_stream;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub(super) const NOTE: &str = "这是深度解压的恢复目录。node-* 包含已校验的中间结果；发生中断时可从这里恢复文件。此目录不保存密码。\r\n";
const MAX_RECORDS: usize = 4096;
const MAX_ENTRIES: usize = 200_000;
const MAX_HOLDS: usize = 4096;
const MAX_INDEX_BYTES: u64 = 32768;
const CHANGED: &str = "恢复目录已变化，请重新检查";
type Result<T> = std::result::Result<T, String>;
fn io(e: std::io::Error) -> String {
    e.to_string()
}

#[derive(Debug, Serialize, Deserialize)]
struct Receipt {
    path: PathBuf,
    revision: String,
}

#[derive(Debug, Serialize)]
pub struct Folder {
    pub id: String,
    pub path: String,
    pub bytes: u64,
    pub files: usize,
    pub modified_ms: u64,
    pub revision: String,
    pub can_recycle: bool,
    pub complete: bool,
    pub session: Option<u64>,
    pub busy: bool,
}

// Held through shell-item preparation. No arbitrary paths from the webview.
pub struct Review {
    _pins: Vec<File>,
    pub paths: Vec<String>,
}

fn home() -> Result<PathBuf> {
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("无法定位本机应用数据")?;
    if !root.is_absolute() {
        return Err("无效的本机应用数据目录".into());
    }
    Ok(root.join("qing-zip"))
}
fn id(path: &Path) -> Option<String> {
    let leaf = path.file_name()?.to_str()?;
    let digits = leaf.strip_prefix("deep-")?;
    (digits.len() == 32 && digits.bytes().all(|b| b.is_ascii_hexdigit())).then(|| leaf.into())
}
fn node(name: &str) -> bool {
    let Some((a, b)) = name.strip_prefix("node-").and_then(|n| n.split_once('-')) else {
        return false;
    };
    [a, b]
        .iter()
        .all(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
}

fn inspect(root: &Path, mut holds: Option<&mut Vec<File>>) -> Result<Folder> {
    let id = id(root).ok_or(CHANGED)?;
    if !root.is_absolute() {
        return Err(CHANGED.into());
    }
    no_links(root)?;
    let parents = engine_stream::pin_parent_names(root).map_err(io)?;
    let mut note = engine_stream::open_source_leaf(&root.join("恢复说明.txt")).map_err(io)?;
    if note.metadata().map_err(io)?.len() != NOTE.len() as u64 {
        return Err(CHANGED.into());
    }
    let mut note_bytes = vec![0u8; NOTE.len()];
    note.read_exact(&mut note_bytes).map_err(io)?;
    if note_bytes != NOTE.as_bytes() {
        return Err(CHANGED.into());
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"qing-zip deep recovery v1");
    let mut folder = Folder {
        id,
        path: root.to_str().ok_or(CHANGED)?.to_owned(),
        bytes: 0,
        files: 0,
        modified_ms: 0,
        revision: String::new(),
        can_recycle: false,
        complete: true,
        session: None,
        busy: false,
    };
    let mut managed = true;
    let mut seen = 0usize;
    // Each stack frame retains its open directory until all of its children
    // have been read. Reparse points, hard links and new root types fail closed.
    let mut remaining = vec![(root.to_owned(), 0usize)];
    let mut ancestors = Vec::new();
    while let Some((path, depth)) = remaining.pop() {
        if depth > 256 || seen >= MAX_ENTRIES {
            folder.complete = false;
            break;
        }
        seen += 1;
        ancestors.truncate(depth);
        let file = File::options()
            .access_mode(0x80)
            .share_mode(1)
            .custom_flags(0x02200000)
            .open(&path)
            .map_err(io)?;
        let meta = crate::private_stage::checked_metadata(&file)?;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(CHANGED.into());
        }
        let (volume, object) = directory_identity(&file)?;
        let relative = path
            .strip_prefix(root)
            .map_err(|_| CHANGED)?
            .to_str()
            .ok_or(CHANGED)?;
        if depth == 1
            && !(meta.is_dir() && node(relative) || meta.is_file() && relative == "恢复说明.txt")
        {
            managed = false;
        }
        hasher.update(&(relative.len() as u64).to_le_bytes());
        hasher.update(relative.as_bytes());
        hasher.update(&volume.to_le_bytes());
        hasher.update(&object.to_le_bytes());
        hasher.update(&meta.file_attributes().to_le_bytes());
        hasher.update(&meta.creation_time().to_le_bytes());
        hasher.update(&meta.last_write_time().to_le_bytes());
        hasher.update(&meta.len().to_le_bytes());
        let millis = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |t| t.as_millis() as u64);
        folder.modified_ms = folder.modified_ms.max(millis);
        if let Some(ref mut holds) = holds {
            if holds.len() >= MAX_HOLDS {
                return Err("所选恢复目录条目过多，请分批处理".into());
            }
            holds.push(file.try_clone().map_err(io)?);
        }
        if meta.is_dir() {
            if depth == 0 {
                validate_transaction_root(&file, root)?;
            }
            let start = remaining.len();
            for entry in fs::read_dir(&path).map_err(io)? {
                if remaining.len() + seen >= MAX_ENTRIES {
                    folder.complete = false;
                    break;
                }
                remaining.push((entry.map_err(io)?.path(), depth + 1));
            }
            remaining[start..].sort_unstable_by(|a, b| b.0.cmp(&a.0));
            ancestors.push(file);
        } else if meta.is_file() {
            folder.bytes = folder.bytes.saturating_add(meta.len());
            if relative != "恢复说明.txt" {
                folder.files += 1;
            }
        } else {
            return Err(CHANGED.into());
        }
    }
    folder.revision = hasher.finalize().to_hex().to_string();
    folder.can_recycle = managed && folder.complete && seen + parents.len() <= MAX_HOLDS;
    if let Some(holds) = holds {
        holds.extend(parents);
    }
    Ok(folder)
}

fn index(root: &Path) -> PathBuf {
    root.join("DeepRecoveryIndex")
}

fn save(base: &Path, path: &Path, folder: &Folder) -> Result<()> {
    let dir = index(base);
    no_links(&dir)?;
    fs::create_dir_all(&dir).map_err(io)?;
    let _directory = engine_stream::pin_directory_metadata(&dir)?;
    let target = dir.join(format!("{}.json", folder.id));
    let mut file = tempfile::NamedTempFile::new_in(&dir).map_err(io)?;
    let receipt = Receipt {
        path: path.to_path_buf(),
        revision: if folder.can_recycle {
            folder.revision.clone()
        } else {
            String::new()
        },
    };
    let bytes = serde_json::to_vec(&receipt).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_INDEX_BYTES {
        return Err(CHANGED.into());
    }
    file.write_all(&bytes).map_err(io)?;
    file.as_file().sync_all().map_err(io)?;
    // Never re-bless new files that a user may have added after the first pause.
    file.persist_noclobber(target)
        .map_err(|e| e.error.to_string())?;
    Ok(())
}

pub(super) fn snapshot(path: &Path) -> Result<Folder> {
    let folder = inspect(path, None)?;
    if !folder.complete {
        return Err("无法核对全部恢复文件".into());
    }
    Ok(folder)
}

pub(super) fn record(path: &Path, folder: &Folder) -> Result<()> {
    save(&home()?, path, folder)
}

fn load(path: &Path) -> Result<Receipt> {
    let file = engine_stream::pin(path)?;
    if file.metadata().map_err(io)?.len() > MAX_INDEX_BYTES {
        return Err(CHANGED.into());
    }
    let record: Receipt = serde_json::from_reader(&*file).map_err(|e| e.to_string())?;
    if id(&record.path).as_deref() != path.file_stem().and_then(|v| v.to_str()) {
        return Err(CHANGED.into());
    }
    Ok(record)
}

// Retire only our small, ID-matched receipt, after the corresponding
// directory has actually gone. Never prune existing recovery data by age.
fn retire(base: &Path, old: &Path) -> Result<()> {
    let key = id(old).ok_or(CHANGED)?;
    let dir = index(base);
    let _pin = engine_stream::pin_directory_metadata(&dir)?;
    let path = dir.join(format!("{key}.json"));
    let receipt = load(&path)?;
    if receipt.path != old || old.try_exists().map_err(io)? {
        return Err(CHANGED.into());
    }
    fs::remove_file(path).map_err(io)
}

pub fn retire_missing(old: &Path) {
    if let Ok(base) = home() {
        let _ = retire(&base, old);
    }
}

fn folders(base: &Path) -> Result<Vec<Folder>> {
    let mut sources = BTreeMap::<PathBuf, String>::new();
    for (dir, indexed) in [(base.join("DeepRecovery"), false), (index(base), true)] {
        if !dir.try_exists().map_err(io)? {
            continue;
        }
        let _pin = engine_stream::pin_directory_metadata(&dir)?;
        for (i, entry) in fs::read_dir(&dir).map_err(io)?.enumerate() {
            if i >= MAX_RECORDS {
                return Err("恢复目录记录过多，请打开恢复位置查看".into());
            }
            let path = entry.map_err(io)?.path();
            if indexed && path.extension().is_some_and(|ext| ext == "json") {
                if let Ok(record) = load(&path) {
                    sources.insert(record.path, record.revision);
                }
            } else if !indexed && id(&path).is_some() {
                sources.insert(path, String::new());
            }
        }
    }
    let mut out = Vec::new();
    for (path, revision) in sources {
        if let Ok(mut folder) = inspect(&path, None) {
            folder.can_recycle &= !revision.is_empty() && folder.revision == revision;
            out.push(folder);
        }
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.modified_ms));
    Ok(out)
}

pub fn list() -> Result<Vec<Folder>> {
    folders(&home()?)
}

fn review(base: &Path, selected: &[(String, String)]) -> Result<Review> {
    if selected.is_empty() || selected.len() > 32 {
        return Err("请选择 1 至 32 个恢复目录".into());
    }
    let mut pins = Vec::new();
    let mut paths = Vec::new();
    let mut receipts = Vec::new();
    for (key, expected) in selected {
        if id(Path::new(key)).as_ref() != Some(key) || expected.is_empty() {
            return Err(CHANGED.into());
        }
        let path = index(base).join(format!("{key}.json"));
        let record = load(&path)?;
        if record.revision != *expected || receipts.contains(&path) {
            return Err(CHANGED.into());
        }
        let current = inspect(&record.path, Some(&mut pins))?;
        if !current.can_recycle || current.revision != *expected || current.id != *key {
            return Err(CHANGED.into());
        }
        paths.push(current.path);
        receipts.push(path);
    }
    Ok(Review { _pins: pins, paths })
}

pub fn review_selection(selected: &[(String, String)]) -> Result<Review> {
    review(&home()?, selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_changed_and_unmanaged_copies_never_authorize_cleanup() {
        let t = tempfile::tempdir().unwrap();
        let root = t
            .path()
            .join("DeepRecovery")
            .join("deep-0123456789abcdef0123456789abcdef");
        fs::create_dir_all(root.join("node-0-1")).unwrap();
        fs::write(root.join("恢复说明.txt"), NOTE).unwrap();
        fs::write(root.join("node-0-1/test.txt"), b"data").unwrap();
        let previous = folders(t.path()).unwrap().pop().unwrap();
        assert!(!previous.can_recycle);
        let request = vec![(previous.id.clone(), previous.revision.clone())];
        assert!(review(t.path(), &request).is_err());
        save(t.path(), &root, &snapshot(&root).unwrap()).unwrap();
        let saved = folders(t.path()).unwrap().pop().unwrap();
        assert!(saved.can_recycle);
        assert_eq!(saved.files, 1);
        assert_eq!(saved.bytes, NOTE.len() as u64 + 4);
        assert_eq!(review(t.path(), &request).unwrap().paths, vec![saved.path]);
        assert!(review(t.path(), &[request[0].clone(), request[0].clone()]).is_err());
        fs::write(root.join("node-0-1/user.txt"), b"keep").unwrap();
        assert!(!folders(t.path()).unwrap().pop().unwrap().can_recycle);
        assert!(review(t.path(), &request).is_err());
        assert!(save(t.path(), &root, &snapshot(&root).unwrap()).is_err());
        assert!(review(t.path(), &[("../deep-foo".into(), "a".into())]).is_err());
        assert_eq!(fs::read(root.join("node-0-1/user.txt")).unwrap(), b"keep");
        assert!(retire(t.path(), &root).is_err());
        assert_ne!(snapshot(&root).unwrap().revision, saved.revision);
        let moved = t.path().join("other");
        fs::rename(&root, &moved).unwrap();
        retire(t.path(), &root).unwrap();
        assert_eq!(fs::read_dir(index(t.path())).unwrap().count(), 0);
        assert_eq!(fs::read(moved.join("node-0-1/user.txt")).unwrap(), b"keep");
    }
}
