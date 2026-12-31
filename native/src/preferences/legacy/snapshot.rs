//! Take a read-only, size-limited copy. Recovery by the DB library must only
//! ever touch its in-memory environment. Never create LOCK or repair the source.
use super::{Options, import_file};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
        GetFileInformationByHandle,
    },
};

const LIMIT: u64 = 64 * 1024 * 1024;
pub(super) const LOCAL: &str = r"dev.openarchive.app\EBWebView\Default\Local Storage\leveldb";

fn ordinary(path: &Path, directory: bool) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0 | FILE_FLAG_BACKUP_SEMANTICS.0);
    if directory {
        // Pin each directory name without blocking ordinary reads and writes below it.
        options
            .access_mode(FILE_READ_ATTRIBUTES.0)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
        || (directory && !meta.is_dir())
        || (!directory && !meta.is_file())
    {
        return Err(io::Error::other("旧配置包含特殊路径"));
    }
    Ok(file)
}

fn pin_directory(path: &Path) -> anyhow::Result<Option<Vec<File>>> {
    anyhow::ensure!(path.is_absolute(), "旧配置路径必须为绝对路径");
    let mut pinned = Vec::new();
    for dir in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if dir.parent().is_none() {
            continue;
        }
        match ordinary(dir, true) {
            Ok(file) => pinned.push(file),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(Some(pinned))
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
struct Stamp {
    index: u64,
    modified: u64,
    len: u64,
}

fn stamp(file: &File) -> anyhow::Result<Stamp> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the borrowed handle is live until after the synchronous call.
    unsafe {
        GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info)?;
    }
    let meta = file.metadata()?;
    Ok(Stamp {
        index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        modified: meta.last_write_time(),
        len: meta.len(),
    })
}

fn files(dir: &Path) -> anyhow::Result<BTreeMap<PathBuf, Stamp>> {
    let mut entries = BTreeMap::new();
    let mut remaining = LIMIT;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if !import_file(&name.to_string_lossy()) {
            continue;
        }
        let identity = stamp(&ordinary(&entry.path(), false)?)?;
        remaining = remaining
            .checked_sub(identity.len)
            .ok_or_else(|| anyhow::anyhow!("旧配置过大"))?;
        anyhow::ensure!(entries.len() < 4096, "旧配置文件数量异常");
        entries.insert(PathBuf::from(name), identity);
    }
    Ok(entries)
}

pub(super) fn copy(root: &Path, opts: &Options, memory: &Path) -> anyhow::Result<bool> {
    let dir = root.join(LOCAL);
    let Some(_pinned) = pin_directory(&dir)? else {
        return Ok(false);
    };
    let before = files(&dir)?;
    if before.is_empty() {
        return Ok(false);
    }
    anyhow::ensure!(
        before.contains_key(Path::new("CURRENT")),
        "缺少旧配置的 CURRENT 记录"
    );
    let changed = "旧配置正在变化，请关闭旧版后再打开。";
    // Chromium opens the existing lock file for writing for the lifetime of
    // its database. Refuse a live copy without holding that lock ourselves.
    match fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(dir.join("LOCK"))
    {
        Ok(file) => anyhow::ensure!(
            file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "旧配置包含特殊文件"
        ),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) if e.raw_os_error() == Some(32) => anyhow::bail!(changed),
        Err(e) => return Err(e.into()),
    }
    opts.env.mkdir(memory)?;
    for (name, identity) in &before {
        let mut source = ordinary(&dir.join(name), false)?;
        anyhow::ensure!(stamp(&source)? == *identity, changed);
        let mut target = opts.env.open_writable_file(&memory.join(name))?;
        let count = io::copy(&mut (&mut source).take(identity.len + 1), &mut target)?;
        anyhow::ensure!(
            count == identity.len && stamp(&source)? == *identity,
            changed
        );
    }
    anyhow::ensure!(files(&dir)? == before, changed);
    Ok(true)
}
