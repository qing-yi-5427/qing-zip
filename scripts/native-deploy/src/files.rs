//! Open once for content checks and mutation. Rename never replaces an
//! occupant. Reject ambiguous links or metadata instead of discarding them.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    mem::{offset_of, size_of},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
};
use windows_sys::Win32::{
    Foundation::{GENERIC_READ, GENERIC_WRITE},
    Storage::FileSystem::*,
};

// Windows recognizes device names even when they occur in a directory or
// have an extension. Validate the spelling before touching the filesystem.
pub fn valid_component(value: &str) -> bool {
    if value.is_empty() || value.ends_with([' ', '.']) {
        return false;
    }
    let stem = value
        .split('.')
        .next()
        .unwrap()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return false;
    }
    if let Some(number) = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
    {
        return !matches!(
            number,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        );
    }
    true
}

pub fn valid_root(value: &str) -> bool {
    let b = value.as_bytes();
    b.len() > 3
        && b[0].is_ascii_alphabetic()
        && &b[1..3] == b":\\"
        && !value[3..].contains(['/', ':', '<', '>', '"', '|', '*', '?'])
        && !value.chars().any(char::is_control)
        && value[3..].split('\\').all(valid_component)
}

// No CreateDirectory recursion through redirected ancestors.
pub fn directory(path: &Path, create: bool) -> Result<bool> {
    for parent in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        match fs::symlink_metadata(parent) {
            Ok(m) if m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {}
            Ok(_) => {
                return Err(format!(
                    "「{}」不是普通目录。请保留原内容并换一个位置。",
                    parent.display()
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if !create {
                    return Ok(false);
                }
                fs::create_dir(parent)
                    .map_err(|e| format!("无法创建「{}」。{e}", parent.display()))?;
            }
            Err(e) => return Err(format!("无法核对「{}」。{e}", parent.display())),
        }
    }
    Ok(true)
}

fn ordinary(file: &File) -> bool {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let mut bytes = [0u64; 64];
    // A single unnamed data stream is all a package file owns. A larger
    // record, extra streams, multiple links, or an unsupported query stop
    // removal. No alternate stream is opened, created or modified.
    unsafe {
        if GetFileInformationByHandle(file.as_raw_handle(), &mut info) == 0
            || info.nNumberOfLinks != 1
            || info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY)
                != 0
            || GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileStreamInfo,
                bytes.as_mut_ptr().cast(),
                size_of_val(&bytes) as u32,
            ) == 0
        {
            return false;
        }
        let first = &*bytes.as_ptr().cast::<FILE_STREAM_INFO>();
        first.NextEntryOffset == 0
            && first.StreamNameLength == 14
            && std::slice::from_raw_parts(
                bytes
                    .as_ptr()
                    .cast::<u8>()
                    .add(offset_of!(FILE_STREAM_INFO, StreamName))
                    .cast::<u16>(),
                7,
            )
            .iter()
            .copied()
            .eq("::$DATA".encode_utf16())
    }
}

fn open(path: &Path, change: bool) -> Result<Option<File>> {
    if !directory(path.parent().unwrap(), false)? {
        return Ok(None);
    }
    let mut options = OpenOptions::new();
    options
        .read(true)
        .access_mode(GENERIC_READ | if change { DELETE } else { 0 })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ);
    match options.open(path) {
        Ok(file) if ordinary(&file) => Ok(Some(file)),
        Ok(_) => Err(format!(
            "「{}」存在额外文件信息，无法安全替换或移除。请先保留副本。",
            path.display()
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!(
            "无法访问「{}」。请先关闭正在使用它的程序。{e}",
            path.display()
        )),
    }
}

fn finish(digest: Sha256) -> String {
    digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn hash(file: &mut File) -> Result<String> {
    let mut digest = Sha256::new();
    let mut bytes = [0u8; 65536];
    loop {
        let n = file
            .read(&mut bytes)
            .map_err(|e| format!("无法读取程序文件。{e}"))?;
        if n == 0 {
            break;
        }
        digest.update(&bytes[..n]);
    }
    Ok(finish(digest))
}

pub fn observed(path: &Path) -> Result<Option<String>> {
    open(path, false)?.as_mut().map(hash).transpose()
}

// Do this before asking the application to remove optional integrations.
// The handle is closed here. The real move must still recheck the bytes.
pub fn preflight_removal(path: &Path) -> Result<()> {
    let file = open(path, true)?.ok_or_else(|| format!("「{}」已移走。", path.display()))?;
    let metadata = file
        .metadata()
        .map_err(|e| format!("无法检查「{}」。{e}", path.display()))?;
    if metadata.permissions().readonly() {
        return Err(format!(
            "「{}」为只读文件。请检查文件属性后重试。",
            path.display()
        ));
    }
    Ok(())
}

fn checked(path: &Path, expected: &str) -> Result<File> {
    let mut file = open(path, true)?.ok_or_else(|| format!("「{}」已移走。", path.display()))?;
    if hash(&mut file)? != expected {
        return Err(format!("「{}」已更改，已停止操作。", path.display()));
    }
    Ok(file)
}

fn rename(file: &File, dest: &Path) -> Result<()> {
    directory(dest.parent().unwrap(), true)?;
    let mut wide: Vec<_> = dest
        .as_os_str()
        .encode_wide()
        .map(|u| if u == 47 { 92 } else { u })
        .collect();
    let length = wide.len() * 2;
    wide.push(0);
    // FILE_RENAME_INFO ends in a variable-length UTF-16 path. Zeroing the
    // aligned buffer also leaves ReplaceIfExists FALSE and RootDirectory NULL.
    let total = size_of::<FILE_RENAME_INFO>() + length;
    let mut storage = vec![0u64; total.div_ceil(8)];
    let ok = unsafe {
        let data = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        (*data).FileNameLength = length as u32;
        std::ptr::copy_nonoverlapping(
            wide.as_ptr(),
            data.cast::<u8>()
                .add(offset_of!(FILE_RENAME_INFO, FileName))
                .cast::<u16>(),
            wide.len(),
        );
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileRenameInfo,
            data.cast(),
            total as u32,
        )
    };
    if ok == 0 {
        return Err(format!(
            "无法移动到「{}」。请检查文件是否已存在或正在使用。{}",
            dest.display(),
            io::Error::last_os_error()
        ));
    }
    Ok(())
}

pub fn move_checked(source: &Path, dest: &Path, expected: &str) -> Result<()> {
    rename(&checked(source, expected)?, dest)
}

fn discard(file: &File) -> Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )
    };
    if ok == 0 {
        return Err(format!("无法清理暂存文件。{}", io::Error::last_os_error()));
    }
    Ok(())
}

pub fn discard_checked(path: &Path, expected: &str) -> Result<()> {
    discard(&checked(path, expected)?)
}

/// Copy ordinary bytes across volumes. Do not inherit source streams or
/// metadata. A failed copy can only discard its own newly-created handle.
pub fn copy(source: &Path, dest: &Path, expected: &str) -> Result<()> {
    let mut input = open(source, false)?.ok_or("安装包不完整。请重新下载安装包。")?;
    directory(dest.parent().unwrap(), true)?;
    let output = &mut OpenOptions::new()
        .write(true)
        .create_new(true)
        .access_mode(GENERIC_WRITE | DELETE)
        .share_mode(0)
        .open(dest)
        .map_err(|e| format!("无法创建临时文件「{}」。{e}", dest.display()))?;
    let mut digest = Sha256::new();
    let mut bytes = [0u8; 65536];
    let result = (|| {
        use std::io::Write;
        loop {
            let n = input.read(&mut bytes)?;
            if n == 0 {
                break;
            }
            digest.update(&bytes[..n]);
            output.write_all(&bytes[..n])?;
        }
        output.sync_all()?;
        if finish(digest) != expected {
            return Err(io::Error::other("内容校验失败，请重新下载安装包。"));
        }
        Ok(())
    })();
    if let Err(e) = result {
        let _ = discard(output);
        return Err(format!("写入「{}」失败。{e}", dest.display()));
    }
    Ok(())
}
