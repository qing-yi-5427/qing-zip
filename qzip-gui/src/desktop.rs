//! Native desktop integration. Never executes selected file contents.
mod clipboard;
mod files;
mod recycle;
mod reveal;
pub use clipboard::{ClipboardSelection, ClipboardSequence, ClipboardText, CreatedFiles, LocalFiles};
pub use files::{copy_archive, copy_archive_file, save_archive_as, save_archive_file_as};
pub(crate) use files::{copy_inner, copy_inner_file};
pub use reveal::{reveal_path, RevealTarget};
use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};
use windows::{
    core::{GUID, PCWSTR},
    Win32::{
        Foundation::{HANDLE, HGLOBAL, HWND},
        Storage::FileSystem::{
            GetDriveTypeW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        },
        System::{Com::*, DataExchange::*, Memory::*},
        UI::Shell::*,
    },
};
const MAX_RECYCLE_PATHS: usize = 512;
const MAX_CLIPBOARD: usize = 2 * 1024 * 1024;
fn wide(s: &str) -> Result<Vec<u16>, String> {
    if s.contains('\0') {
        return Err("路径包含无效字符".into());
    }
    let v: Vec<_> = s.encode_utf16().chain(Some(0)).collect();
    if v.len() > 32768 {
        return Err("路径过长".into());
    }
    Ok(v)
}
pub(crate) fn no_links(path: &Path) -> Result<(), String> {
    for p in path.ancestors() {
        match fs::symlink_metadata(p) {
            Ok(m) => {
                use std::os::windows::fs::MetadataExt;
                if m.file_type().is_symlink() || m.file_attributes() & 0x400 != 0 {
                    return Err("不支持符号链接或重解析点".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}
fn absolute(path: &str) -> Result<PathBuf, String> {
    wide(path)?;
    if path.starts_with(r"\\.\") || path.starts_with(r"\\?\") {
        return Err("不支持设备命名空间路径".into());
    }
    if path.is_empty() {
        return Err("请选择路径".into());
    }
    let p = std::path::absolute(path).map_err(|e| e.to_string())?;
    no_links(&p)?;
    Ok(p)
}
// Preserve the filesystem spelling of distinct names in case-sensitive directories.
pub(crate) fn canonical_spelling(path: &Path, directory: bool) -> Result<String, String> {
    let path = qzip_core::engine::canonical_input_path(path, directory).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => "来源不存在或已移动。".to_string(),
        std::io::ErrorKind::PermissionDenied => "无法读取来源，请检查访问权限或文件是否被占用。".to_string(),
        std::io::ErrorKind::InvalidData => "路径不能包含链接或重解析点".to_string(),
        std::io::ErrorKind::InvalidInput if directory => "请选择普通文件夹".to_string(),
        std::io::ErrorKind::InvalidInput => "请选择普通压缩文件".to_string(),
        _ => error.to_string(),
    })?
        .into_os_string()
        .into_string()
        .map_err(|_| "无法识别来源路径。".to_owned())?;
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        Ok(format!(r"\\{unc}"))
    } else {
        Ok(path.strip_prefix(r"\\?\").unwrap_or(&path).to_string())
    }
}
fn existing(path: &str) -> Result<PathBuf, String> {
    let p = absolute(path)?;
    if !p.exists() {
        return Err("路径不存在".into());
    }
    Ok(p)
}
#[derive(Serialize)]
pub struct KnownFolders {
    pub desktop: String,
    pub documents: String,
    pub pictures: String,
    pub downloads: String,
    pub home: String,
}
fn known(id: &GUID) -> Result<String, String> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).map_err(|e| e.to_string())?;
        let text = p.to_string().map_err(|e| e.to_string());
        CoTaskMemFree(Some(p.0.cast()));
        text
    }
}
pub fn known_folders() -> Result<KnownFolders, String> {
    Ok(KnownFolders {
        desktop: known(&FOLDERID_Desktop)?,
        documents: known(&FOLDERID_Documents)?,
        pictures: known(&FOLDERID_Pictures)?,
        downloads: known(&FOLDERID_Downloads)?,
        home: known(&FOLDERID_Profile)?,
    })
}
#[derive(Debug, Serialize)]
pub struct DirectoryEntry {
    pub name: String,
    pub path: String,
}
pub fn list_directory(path: String) -> Result<Vec<DirectoryEntry>, String> {
    subfolders(&path, &std::sync::atomic::AtomicBool::new(false)).map(|(_, entries)| entries)
}

/// Called only when the user explicitly opens the destination browser. The
/// displayed spelling must be the exact spelling that goes back to the field.
pub fn subfolders(
    path: &str,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<(String, Vec<DirectoryEntry>), String> {
    let check = || {
        if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
            Err("已取消读取子文件夹。")
        } else {
            Ok(())
        }
    };
    check()?;
    let p = existing(path)?;
    if !p.is_dir() {
        return Err("请选择文件夹".into());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&p).map_err(|e| e.to_string())? {
        check()?;
        let e = entry.map_err(|e| e.to_string())?;
        // Windows exposes the directory bit in the enumeration record.
        // Skip ordinary files before reopening candidate directories.
        if !e.file_type().map_err(|e| e.to_string())?.is_dir() {
            continue;
        }
        let m = fs::symlink_metadata(e.path()).map_err(|e| e.to_string())?;
        use std::os::windows::fs::MetadataExt;
        if m.is_dir() && !m.file_type().is_symlink() && m.file_attributes() & 0x400 == 0 {
            out.push(DirectoryEntry {
                name: folder_spelling(e.file_name())?,
                path: folder_spelling(e.path().into_os_string())?,
            });
            if out.len() > 10000 {
                return Err("子文件夹数量超过显示限制".into());
            }
        }
    }
    check()?;
    out.sort_by_cached_key(|e| e.name.to_lowercase());
    Ok((folder_spelling(p.into_os_string())?, out))
}

fn folder_spelling(value: std::ffi::OsString) -> Result<String, String> {
    value.into_string().map_err(|_| "无法完整显示文件夹名称，请手动填写目标目录。".into())
}

#[cfg(test)]
mod destination_tests {
    use super::{folder_spelling, subfolders};
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn invalid_folder_names_are_never_coerced_to_a_different_target() {
        assert!(folder_spelling(OsString::from_wide(&[0xD810])).is_err());
        assert_eq!(folder_spelling(OsString::from("资料\u{fffd}")).unwrap(), "资料\u{fffd}");
    }

    #[test]
    fn an_abandoned_request_returns_before_any_path_lookups() {
        assert_eq!(subfolders("", &AtomicBool::new(true)).unwrap_err(), "已取消读取子文件夹。");
    }
}
type ClipboardExport = qzip_core::engine::ShellDragDirectory;
static CLIPBOARD_EXPORTS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, ClipboardExport>>,
> = std::sync::LazyLock::new(Default::default);

pub fn clipboard_directory() -> Result<String, String> {
    let directory = ClipboardExport::create()?;
    let path = directory.path().to_str().ok_or("临时目录编码无效")?.to_owned();
    CLIPBOARD_EXPORTS.lock().map_err(|_| "剪贴板导出暂不可用")?
        .insert(path.clone(), directory);
    Ok(path)
}

fn take_clipboard_export(dest: &str) -> Result<Option<ClipboardExport>, String> {
    Ok(CLIPBOARD_EXPORTS.lock().map_err(|_| "剪贴板导出暂不可用")?.remove(dest))
}

pub fn discard_clipboard_export(dest: String) -> Result<(), String> {
    drop(take_clipboard_export(&dest)?);
    Ok(())
}

pub fn publish_clipboard_export(
    hwnd: isize, dest: String, members: Vec<String>,
) -> Result<(), String> {
    let export = take_clipboard_export(&dest)?.ok_or("剪贴板导出已结束")?;
    let _pin = export.pin_for_read()?;
    let paths = checked_export_paths(export.path(), export_paths(export.path(), &members)?)?;
    let owner = clipboard_owner(hwnd)?;
    publish_paths(owner, &paths, Some(&export))
}

/// Both clipboard and OLE export validate the completed selection while
/// holding its directory pin. Never publish a parent or unrelated path.
pub(crate) fn checked_export_paths(root: &Path, paths: Vec<String>) -> Result<Vec<String>, String> {
    let paths = checked_paths(paths)?;
    let root = canonical_spelling(root, true)?;
    if !paths.iter().all(|p| Path::new(p).starts_with(&root) && p != &root) {
        return Err("所选文件不在本次导出目录中".into());
    }
    // Canonicalization may expand aliases and increase the UTF-16 budget.
    check_file_drop_capacity(&paths)?;
    Ok(paths)
}
/// Use the same projection as extraction, including POSIX dot prefixes,
/// reserved device names and characters Windows maps to underscores.
pub(crate) fn export_paths(root: &Path, members: &[String]) -> Result<Vec<String>, String> {
    let paths = members.iter().map(|name| {
        let relative = qzip_core::engine::validate_name(name)?;
        Ok(root.join(relative).to_string_lossy().into_owned())
    }).collect::<Result<Vec<_>, String>>()?;
    check_file_drop_capacity(&paths)?;
    Ok(paths)
}
pub(crate) fn checked_paths(paths: Vec<String>) -> Result<Vec<String>, String> {
    check_file_drop_capacity(&paths)?;
    canonical_paths(paths)
}
fn canonical_paths(paths: Vec<String>) -> Result<Vec<String>, String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for p in paths {
        if !Path::new(&p).is_absolute() {
            return Err("文件列表必须使用完整路径".into());
        }
        let path = existing(&p)?;
        let p = canonical_spelling(&path, path.is_dir())?;
        if seen.insert(p.clone()) {
            out.push(p)
        }
    }
    Ok(out)
}
pub(crate) fn check_file_drop_capacity(paths: &[String]) -> Result<usize, String> {
    if paths.is_empty() { return Err("请选择至少一个文件或文件夹".into()); }
    let mut bytes = 22;
    for path in paths {
        let units = path.encode_utf16().count() + 1;
        if units > 32768 || path.contains('\0') {
            return Err("文件列表包含无效或过长的路径".into());
        }
        bytes += units * 2;
        if bytes > MAX_CLIPBOARD { return Err("系统文件列表超过 2 MiB，请分批选择".into()); }
    }
    Ok(bytes)
}
fn drop_payload(paths: &[String]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(check_file_drop_capacity(paths)?);
    out.resize(20, 0);
    out[..4].copy_from_slice(&20u32.to_le_bytes());
    out[16..20].copy_from_slice(&1u32.to_le_bytes());
    for p in paths {
        for unit in wide(p)? {
            out.extend_from_slice(&unit.to_le_bytes())
        }
    }
    out.extend_from_slice(&[0, 0]);
    Ok(out)
}
fn validate_drop_payload(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 22 || bytes.len() > MAX_CLIPBOARD {
        return Err("剪贴板文件列表大小无效".into());
    }
    let offset = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
    let is_wide = u32::from_le_bytes(bytes[16..20].try_into().unwrap()) != 0;
    if offset < 20 || offset >= bytes.len() {
        return Err("剪贴板文件列表偏移无效".into());
    }
    let data = &bytes[offset..];
    if is_wide {
        if offset % 2 != 0
            || data.len() % 2 != 0
            || !data
                .chunks_exact(2)
                .map(|x| u16::from_le_bytes([x[0], x[1]]))
                .collect::<Vec<_>>()
                .windows(2)
                .any(|w| w == [0, 0])
        {
            return Err("剪贴板文件列表未完整终止".into());
        }
    } else if !data.windows(2).any(|w| w == [0, 0]) {
        return Err("剪贴板文件列表未完整终止".into());
    }
    Ok(())
}
struct Clipboard;
impl Clipboard {
    fn open(owner: HWND) -> Result<Self, String> {
        for _ in 0..20 {
            if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                return Ok(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err("剪贴板正在被其他程序使用".into())
    }

    /// Hold the clipboard from the version check through the last publication.
    /// Another process cannot replace its contents between check and clear.
    fn replace(owner: HWND, expected: Option<ClipboardSequence>) -> Result<Self, String> {
        Self::open(owner)?.clear(expected)
    }

    fn clear(self, expected: Option<ClipboardSequence>) -> Result<Self, String> {
        if let Some(expected) = expected {
            expected.verify(unsafe { GetClipboardSequenceNumber() })?;
        }
        unsafe { EmptyClipboard() }.map_err(|e| e.to_string())?;
        Ok(self)
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}
struct Memory(HGLOBAL);
impl Memory {
    fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        unsafe {
            let m = Self(GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| e.to_string())?);
            let p = GlobalLock(m.0);
            if p.is_null() {
                return Err("无法写入剪贴板内存".into());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast::<u8>(), bytes.len());
            let _ = GlobalUnlock(m.0);
            Ok(m)
        }
    }
    fn publish(self, format: u32) -> Result<(), String> {
        unsafe {
            SetClipboardData(format, Some(HANDLE(self.0 .0))).map_err(|e| e.to_string())?;
        }
        std::mem::forget(self);
        Ok(())
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::GlobalFree(Some(self.0));
        }
    }
}
fn clipboard_owner(hwnd: isize) -> Result<HWND,String> {
    if std::env::var_os("QING_ZIP_ISOLATED").is_some() {
        return Err("隔离模式无法访问系统剪贴板。".into());
    }
    let handle = HWND(hwnd as *mut _);
    let mut pid = 0;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(handle,Some(&mut pid));
    }
    if pid != std::process::id() {
        return Err("剪贴板窗口不可用".into());
    }
    Ok(handle)
}

pub fn clipboard_paths(
    hwnd: isize,
    paths: Option<Vec<String>>,
) -> Result<Vec<String>, String> {
    let owner = clipboard_owner(hwnd)?;
    clipboard_inner(owner, paths)
}
fn publish_paths(owner: HWND, paths: &[String], export: Option<&ClipboardExport>) -> Result<(), String> {
    publish_drop(owner, &drop_payload(paths)?, export, None)
}
fn publish_drop(
    owner: HWND,
    payload: &[u8],
    export: Option<&ClipboardExport>,
    expected: Option<ClipboardSequence>,
) -> Result<(), String> {
    publish_drop_with(payload, export, || Clipboard::replace(owner, expected).map(Some)).map(|_| ())
}
fn publish_drop_with(
    payload: &[u8],
    export: Option<&ClipboardExport>,
    acquire: impl FnOnce() -> Result<Option<Clipboard>, String>,
) -> Result<bool, String> {
    let data = Memory::from_bytes(payload)?;
    let effect = Memory::from_bytes(&1u32.to_le_bytes())?;
    let format =
        unsafe { RegisterClipboardFormatW(PCWSTR(wide("Preferred DropEffect")?.as_ptr())) };
    if format == 0 {
        return Err("无法注册剪贴板格式".into());
    }
    commit_drop(acquire()?, || data.publish(15), || {
        // Once CF_HDROP is visible another process may use these paths after we exit.
        if let Some(export) = export {
            export.retain_for_shell();
        }
        effect.publish(format)
    })
}
fn commit_drop<G>(
    guard: Option<G>,
    files: impl FnOnce() -> Result<(), String>,
    effect: impl FnOnce() -> Result<(), String>,
) -> Result<bool, String> {
    let Some(_clip) = guard else { return Ok(false) };
    files()?;
    effect().map_err(|e| format!("已复制文件列表，但无法指定复制方式。{e}"))?;
    Ok(true)
}
fn clipboard_inner(owner: HWND, paths: Option<Vec<String>>) -> Result<Vec<String>, String> {
    if let Some(paths) = paths {
        let paths = checked_paths(paths)?;
        publish_paths(owner, &paths, None)?;
        return Ok(paths);
    }
    let _clip = Clipboard::open(owner)?;
    unsafe {
        if IsClipboardFormatAvailable(15).is_err() {
            return Ok(Vec::new());
        }
        let h = GetClipboardData(15).map_err(|e| e.to_string())?;
        let paths = decode_file_list(HGLOBAL(h.0))?;
        drop(_clip);
        if paths.is_empty() { Ok(paths) } else { checked_paths(paths) }
    }
}

fn decode_file_list(mem: HGLOBAL) -> Result<Vec<String>, String> {
    unsafe {
        let size = GlobalSize(mem);
        if size > MAX_CLIPBOARD || size < 22 {
            return Err("剪贴板文件列表过大或已损坏".into());
        }
        let ptr = GlobalLock(mem);
        if ptr.is_null() {
            return Err("无法读取剪贴板内存".into());
        }
        let valid = validate_drop_payload(std::slice::from_raw_parts(ptr.cast::<u8>(), size));
        let _ = GlobalUnlock(mem);
        valid?;
        let drop = HDROP(mem.0);
        let count = DragQueryFileW(drop, u32::MAX, None) as usize;
        let mut out = Vec::new();
        for i in 0..count {
            let len = DragQueryFileW(drop, i as u32, None) as usize;
            if len == 0 || len > 32767 {
                return Err("剪贴板路径长度无效".into());
            }
            let mut text = vec![0u16; len + 1];
            if DragQueryFileW(drop, i as u32, Some(&mut text)) as usize != len {
                return Err("读取剪贴板路径失败".into());
            }
            out.push(String::from_utf16(&text[..len]).map_err(|e| e.to_string())?);
        }
        Ok(out)
    }
}
pub(crate) fn recycle_candidates(paths: Vec<String>) -> Result<Vec<String>, String> {
    if paths.is_empty() || paths.len() > MAX_RECYCLE_PATHS {
        return Err("请选择 1 至 512 个要移到回收站的文件或文件夹".into());
    }
    let paths = canonical_paths(paths)?;
    for path in &paths {
        let p = Path::new(path);
        if p.parent().is_none() || p.file_name().is_none() || path.starts_with("\\\\") {
            return Err("不能将磁盘根目录或网络路径移到回收站".into());
        }
        let root = p.ancestors().last().ok_or("无效磁盘路径")?;
        let root = wide(&root.to_string_lossy())?;
        if unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } != 3 {
            return Err("只支持本地固定磁盘的回收站操作".into());
        }
    }
    Ok(paths)
}
fn recycle_inner_with(paths: Vec<String>, before_perform: impl FnOnce() -> Result<(), String>) -> Result<usize, String> {
    let paths = recycle_candidates(paths)?;
    perform_recycle(&paths, before_perform)
}
pub(crate) fn recycle_reviewed(paths: &[String], expected: &str) -> Result<usize, String> {
    let [path] = paths else { return Err("请刷新后选择一个压缩包。".into()); };
    let review = recycle::Review::new(Path::new(path), expected)?;
    let count = perform_recycle(paths, || review.release())?;
    recycle::confirm_removed(Path::new(path))?;
    Ok(count)
}

pub(crate) fn perform_recycle(paths: &[String], before_perform: impl FnOnce() -> Result<(), String>) -> Result<usize, String> {
    // The app also refuses the action at confirmation. Keep the native shell
    // boundary closed for all isolated callers, including other task types.
    if std::env::var_os("QING_ZIP_ISOLATED").is_some() {
        return Err("隔离模式下未启用系统回收站。".into());
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
    }
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    let _com = Com;
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| e.to_string())?;
        op.SetOperationFlags(
            FOFX_RECYCLEONDELETE
                | FOFX_ADDUNDORECORD
                | FOF_ALLOWUNDO
                | FOF_NOERRORUI
                | FOFX_EARLYFAILURE
                | FOF_SILENT
                | FOF_NOCONFIRMATION
                | FOF_NO_CONNECTED_ELEMENTS,
        )
        .map_err(|e| e.to_string())?;
        for path in paths {
            no_links(Path::new(path))?;
            let p = wide(path)?;
            let item: IShellItem =
                SHCreateItemFromParsingName(PCWSTR(p.as_ptr()), None).map_err(|e| e.to_string())?;
            op.DeleteItem(&item, None).map_err(|e| e.to_string())?;
        }
        before_perform()?;
        op.PerformOperations().map_err(|e| e.to_string())?;
        if op
            .GetAnyOperationsAborted()
            .map_err(|e| e.to_string())?
            .as_bool()
        {
            return Err("回收站操作未全部完成，没有尝试永久删除".into());
        }
        Ok(paths.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ArchiveIdentity {
    volume: u32,
    index: u64,
    size: u64,
    modified: u64,
}
fn archive_identity(file: &File) -> Result<ArchiveIdentity, String> {
    use std::os::windows::io::AsRawHandle;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe {
        GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info)
            .map_err(|e| e.to_string())?;
    }
    if info.nNumberOfLinks != 1 || info.dwFileAttributes & (0x400 | 0x10) != 0 {
        return Err("自动回收不支持链接、重解析点或目录".into());
    }
    Ok(ArchiveIdentity {
        volume: info.dwVolumeSerialNumber,
        index: ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
        size: ((info.nFileSizeHigh as u64) << 32) | info.nFileSizeLow as u64,
        modified: ((info.ftLastWriteTime.dwHighDateTime as u64) << 32)
            | info.ftLastWriteTime.dwLowDateTime as u64,
    })
}
fn readonly_archive(path: &Path) -> Result<File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    no_links(path)?;
    OpenOptions::new().read(true).share_mode(1).custom_flags(0x00200000)
        .open(path).map_err(|e| format!("无法锁定原压缩包，未解压或回收：{e}"))
}
fn volume_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    (ext.len() >= 3 && ext.bytes().all(|c| c.is_ascii_digit()))
        || (ext.len() >= 3 && matches!(ext.as_bytes()[0], b'r' | b'z')
            && ext.as_bytes()[1..].iter().all(u8::is_ascii_digit))
        || lower.rsplit_once(".part").is_some_and(|(_, tail)| {
            tail.strip_suffix(".rar").is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
        })
}
fn check_volume_name(path: &Path) -> Result<(), &'static str> {
    let name = path.file_name().and_then(|v| v.to_str()).ok_or("无效压缩包名称")?;
    if volume_name(name) {
        return Err("不能只回收其中一卷。请在资源管理器中核对整套分卷。");
    }
    Ok(())
}

/// A filename can veto automatic recycling, never authorize it. The worker
/// still proves the pinned format, single volume and published inventory.
pub fn check_recycle_name(path: &Path) -> Result<(), &'static str> {
    check_volume_name(path)?;
    if qzip_core::engine::deep_extract::home_application_extension(path)
        || path.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
            ["exe", "com", "scr", "dll", "sys", "ocx", "cpl", "sfx", "msi", "msp",
             "msu", "msm", "appinstaller", "asar", "iso", "wim", "esd"]
                .iter().any(|e| ext.eq_ignore_ascii_case(e))
        })
    {
        return Err("程序、安装包、文档和系统镜像不自动回收。请取消回收后继续。");
    }
    Ok(())
}

fn single_archive_name(path: &Path) -> Result<(), String> {
    check_volume_name(path)?;
    let name = path.file_name().and_then(|v| v.to_str()).ok_or("无效压缩包名称")?.to_ascii_lowercase();
    let stem = path.file_stem().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase();
    let parent = path.parent().ok_or("无效压缩包路径")?;
    if volume_companion_exists(parent, &name, &stem)?
        || (stem != name && volume_companion_exists(parent, &name, &name)?)
    {
        return Err("检测到关联分卷，已保留所有压缩包。".into());
    }
    Ok(())
}
fn volume_companion_exists(parent: &Path, name: &str, prefix: &str) -> Result<bool, String> {
    use windows::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, HANDLE},
        Storage::FileSystem::{
            FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
            FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
        },
    };
    let pattern = parent.join(format!("{prefix}.*"));
    let pattern = wide(pattern.to_str().ok_or("无效压缩包路径")?)?;
    let mut record = WIN32_FIND_DATAW::default();
    let handle = match unsafe { FindFirstFileExW(
        PCWSTR(pattern.as_ptr()), FindExInfoBasic, (&mut record as *mut WIN32_FIND_DATAW).cast(),
        FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH,
    ) } {
        Ok(handle) => handle,
        Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(false),
        Err(error) => return Err(error.to_string()),
    };
    struct Search(HANDLE);
    impl Drop for Search {
        fn drop(&mut self) { let _ = unsafe { FindClose(self.0) }; }
    }
    let search = Search(handle);
    let prefix = format!("{prefix}.");
    loop {
        let end = record.cFileName.iter().position(|&c| c == 0).unwrap_or(record.cFileName.len());
        let candidate = String::from_utf16_lossy(&record.cFileName[..end]).to_ascii_lowercase();
        if candidate != name && candidate.starts_with(&prefix) && volume_name(&candidate) {
            return Ok(true);
        }
        match unsafe { FindNextFileW(search.0, &mut record) } {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(false),
            Err(error) => return Err(error.to_string()),
        }
    }
}
/// Held for the entire decode and publication. Windows denies writes and renames
/// while the guard is live; no completion claim is accepted from the frontend.
pub(crate) struct ArchiveRecycleGuard {
    file: File,
    path: PathBuf,
    identity: ArchiveIdentity,
}
impl ArchiveRecycleGuard {
    pub(crate) fn acquire(path: &str) -> Result<Self, String> {
        let path = recycle_candidates(vec![path.into()])?.remove(0);
        let path = existing(&path)?;
        check_recycle_name(&path)?;
        single_archive_name(&path)?;
        let file = readonly_archive(&path)?;
        let identity = archive_identity(&file)?;
        Ok(Self { file, path, identity })
    }
    pub(crate) fn file(&self) -> &File { &self.file }
    pub(crate) fn path(&self) -> &Path { &self.path }
    /// This closure does not keep the original handle open. It is used only
    /// after a failed receiver call, never to retry or authorize a move.
    pub(crate) fn preservation_check(&self) -> impl FnOnce() -> bool + 'static {
        let path = self.path.clone();
        let original = self.identity;
        move || readonly_archive(&path)
            .and_then(|file| archive_identity(&file))
            .is_ok_and(|current| current == original)
    }
    pub(crate) fn unchanged(&self) -> Result<(), String> {
        single_archive_name(&self.path)?;
        let current = readonly_archive(&self.path)?;
        if archive_identity(&self.file)? != self.identity || archive_identity(&current)? != self.identity {
            return Err("原压缩包发生改变，解压结果保留，原包未回收".into());
        }
        Ok(())
    }
    pub(crate) fn recycle(self, commit: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let path = self.path.to_string_lossy().into_owned();
        recycle_inner_with(vec![path.clone()], move || {
            // Keep the source pin while the shell prepares the item and checks
            // its namespace. DELETE access is required only when it executes.
            self.unchanged()?;
            commit()?;
            drop(self);
            Ok(())
        })?;
        recycle::confirm_removed(Path::new(&path))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_manual_recycle_is_rejected_before_shell_preparation() {
        // The guard is tested separately from the shell using only ordinary
        // temporary files. No recycle operation is started by this test.
        use qzip_core::engine::{JobControl, ReviewedInput};
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("new.zip");
        std::fs::write(&p, b"first").unwrap();
        let ctl = JobControl::new();
        let saved = ReviewedInput::capture(&p, &ctl).unwrap().revision().to_owned();
        std::fs::write(&p, b"other").unwrap();
        assert!(ReviewedInput::checked(&p, Some(&saved), &ctl).is_err());
        let current = ReviewedInput::capture(&p, &ctl).unwrap();
        let verify = ReviewedInput::checked(&p, Some(current.revision()), &ctl).unwrap();
        assert!(std::fs::write(&p, b"later").is_err());
        drop((current,verify));
        assert_eq!(std::fs::read(&p).unwrap(),b"other");
    }

    #[test]
    fn export_paths_match_windows_extraction_spelling() {
        let root = Path::new(r"C:\out");
        let paths = export_paths(root, &["./a?.txt".into(), "子目录/另一个.txt".into()]).unwrap();
        assert_eq!(paths, [r"C:\out\a_.txt", r"C:\out\子目录\另一个.txt"]);
        assert!(export_paths(root, &["../outside.txt".into()]).is_err());
    }

    #[test]
    fn file_drop_capacity_counts_utf16_bytes_instead_of_selected_roots() {
        let paths: Vec<_> = (0..600).map(|i| format!("C:\\temp\\𠀀-{i:04}.png")).collect();
        let bytes = drop_payload(&paths).unwrap();
        assert_eq!(bytes.len(), 22 + paths.iter().map(|p| (1 + p.encode_utf16().count()) * 2).sum::<usize>());
        assert_eq!(check_file_drop_capacity(&paths).unwrap(), bytes.len());
        validate_drop_payload(&bytes).unwrap();
        let too_large = vec![format!("C:\\{}", "𠀀".repeat(300)); 2000];
        assert!(check_file_drop_capacity(&too_large).is_err());
        assert!(check_file_drop_capacity(&[]).is_err());
    }

    use std::sync::atomic::{AtomicU64, Ordering};
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static N: AtomicU64 = AtomicU64::new(0);
            let p = std::env::temp_dir().join(format!(
                "open-archive-desktop-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn shell_file_lists_resolve_pinned_drag_exports() {
        let export = qzip_core::engine::ShellDragDirectory::create().unwrap();
        let file = export.path().join("drag.txt");
        fs::write(&file, b"payload").unwrap();
        let _pin = export.pin_for_read().unwrap();
        let paths = checked_paths(vec![file.display().to_string()]).unwrap();
        assert_eq!(fs::read(&paths[0]).unwrap(), b"payload");
    }
    #[test]
    fn shell_file_lists_keep_distinct_names_and_fold_aliases() {
        let temp = Temp::new();
        let lower = temp.0.join("sample.txt");
        let upper = temp.0.join("SAMPLE.txt");
        fs::write(&lower, b"lower").unwrap();
        let canonical_parent = canonical_spelling(&temp.0, true).unwrap();
        let expected = |name| Path::new(&canonical_parent).join(name).display().to_string();
        let path_list = || [&lower, &upper, &lower].map(|p| p.display().to_string()).to_vec();
        if upper.exists() {
            assert_eq!(checked_paths(path_list()).unwrap(), vec![expected("sample.txt")]);
        }
        fs::remove_file(&lower).unwrap();
        let enabled = std::process::Command::new("fsutil")
            .args(["file", "setCaseSensitiveInfo"]).arg(&temp.0).arg("enable").output().unwrap();
        if enabled.status.success() {
            fs::write(&lower, b"lower").unwrap();
            File::create_new(&upper).unwrap();
            assert_eq!(checked_paths(path_list()).unwrap(),
                vec![expected("sample.txt"), expected("SAMPLE.txt")]);
        }
    }
    #[test]
    fn automatic_recycle_locks_source_and_checks_identity() {
        let temp=Temp::new();let path=temp.0.join("sample.zip");fs::write(&path,b"test").unwrap();
        let mut guard=ArchiveRecycleGuard::acquire(path.to_str().unwrap()).unwrap();
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        assert!(fs::remove_file(&path).is_err());
        assert!(fs::rename(&path,temp.0.join("moved.zip")).is_err());
        assert!(guard.unchanged().is_ok());
        guard.identity.size+=1;
        assert!(guard.unchanged().is_err());
        drop(guard);assert_eq!(fs::read(path).unwrap(),b"test");
    }
    #[test]
    fn automatic_recycle_rejects_volumes_companions_and_hardlinks() {
        let temp=Temp::new();
        for name in ["a.zip.001","a.7z.001","a.z01","a.r00","a.part01.rar","a.rar","a.exe"] {
            let path=temp.0.join(name);fs::write(&path,b"test").unwrap();
            assert!(ArchiveRecycleGuard::acquire(path.to_str().unwrap()).is_err(),"{name}");
        }
        let path=temp.0.join("a.zip");fs::write(&path,b"test").unwrap();
        assert!(ArchiveRecycleGuard::acquire(path.to_str().unwrap()).is_err());
        let hard=temp.0.join("hard.zip");fs::write(&hard,b"test").unwrap();
        fs::hard_link(&hard,temp.0.join("hard-copy.zip")).unwrap();
        assert!(ArchiveRecycleGuard::acquire(hard.to_str().unwrap()).is_err());
    }
    #[test]
    fn copy_never_overwrites_or_copies_itself() {
        let t = Temp::new();
        let source = t.0.join("archive.zip");
        fs::write(&source, b"archive bytes").unwrap();
        let dest = t.0.join("copy.zip");
        copy_inner(source.to_str().unwrap(), dest.to_str().unwrap()).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"archive bytes");
        assert!(copy_inner(source.to_str().unwrap(), dest.to_str().unwrap()).is_err());
        assert!(copy_inner(source.to_str().unwrap(), source.to_str().unwrap()).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"archive bytes");
        let alias = t.0.join("alias.zip");
        fs::hard_link(&source, &alias).unwrap();
        assert!(copy_inner(
            alias.to_str().unwrap(),
            t.0.join("other.zip").to_str().unwrap()
        )
        .is_err());
    }
    #[test]
    fn save_as_refuses_split_volumes_and_keeps_plain_archives_and_documents_usable() {
        let temp = tempfile::tempdir().unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../qzip-rs/tests/fixtures");
        let save = |src: &Path| {
            let dst = temp.path().join("saved-file");
            let result = save_archive_as(
                src.display().to_string(), dst.display().to_string(), None,
            );
            (result, dst)
        };
        for src in [fixtures.join("original-bandizip/split.zip"), fixtures.join("original-bandizip/split.z01"),
            fixtures.join("deep/rar15/split-store.rar"), fixtures.join("deep/rar15/split-store.r01")] {
            let (result, dst) = save(&src);
            assert!(result.unwrap_err().contains("分卷"), "{}", src.display());
            assert!(!dst.exists());
        }
        let orphan = temp.path().join("orphan.zip");
        fs::copy(fixtures.join("original-bandizip/split.zip"), &orphan).unwrap();
        assert!(save(&orphan).0.is_err());
        for name in ["archive.part01.rar", "archive.7z.001"] {
            let path = temp.path().join(name);
            fs::write(&path, b"single working document").unwrap();
            assert!(save(&path).0.is_err());
            let dst = temp.path().join(format!("{name}.txt"));
            copy_inner(path.to_str().unwrap(), dst.to_str().unwrap()).unwrap();
        }
        for src in [fixtures.join("original-bandizip/created.zipx"), fixtures.join("deep/rar5-m3.rar")] {
            let (result, dst) = save(&src);
            result.unwrap();
            assert_eq!(fs::read(&dst).unwrap(), fs::read(src).unwrap());
            fs::remove_file(dst).unwrap();
        }
    }
    #[test]
    fn archive_copy_preserves_internet_zone_and_refuses_malformed_marker() {
        let t = Temp::new();
        let source = t.0.join("archive.zip");
        let copy = t.0.join("copy.zip");
        let marker = |p: &Path| PathBuf::from(format!("{}:Zone.Identifier", p.display()));
        let bytes = b"[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://example.invalid/archive.zip\r\n";
        fs::write(&source, b"archive data").unwrap();
        fs::write(marker(&source), bytes).unwrap();
        copy_inner(source.to_str().unwrap(), copy.to_str().unwrap()).unwrap();
        assert_eq!(fs::read(marker(&copy)).unwrap(), bytes);
        fs::write(marker(&source), b"not a zone").unwrap();
        let other = t.0.join("other.zip");
        assert!(copy_inner(source.to_str().unwrap(), other.to_str().unwrap()).is_err());
        assert!(!other.exists());
        assert_eq!(fs::read_dir(&t.0).unwrap().count(), 2);
    }
    #[test]
    fn clipboard_directories_are_distinct_and_empty() {
        let first = PathBuf::from(clipboard_directory().unwrap());
        let second = PathBuf::from(clipboard_directory().unwrap());
        assert_ne!(first, second);
        for path in [first, second] {
            assert!(path.starts_with(std::env::temp_dir()));
            assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
            fs::write(path.join("partial"), b"partial extraction").unwrap();
            discard_clipboard_export(path.display().to_string()).unwrap();
            assert!(!path.exists());
        }
    }
    #[test]
    fn directory_tree_contains_only_subdirectories() {
        let t = Temp::new();
        fs::create_dir(t.0.join("child")).unwrap();
        fs::write(t.0.join("file.txt"), b"text").unwrap();
        let rows = list_directory(t.0.to_string_lossy().into_owned()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "child");
    }
    #[test]
    fn clipboard_framing_is_bounded_without_touching_system_clipboard() {
        let b = drop_payload(&["C:\\temporary\\中文.zip".into()]).unwrap();
        assert!(validate_drop_payload(&b).is_ok());
        assert!(validate_drop_payload(&b[..b.len() - 4]).is_err());
        let mut bad = b.clone();
        bad[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(validate_drop_payload(&bad).is_err());
        assert!(drop_payload(&["bad\0name".into()]).is_err());
    }
    #[test]
    fn known_folder_ids_return_absolute_paths_without_listing_contents() {
        let folders = known_folders().unwrap();
        for p in [
            folders.desktop,
            folders.documents,
            folders.pictures,
            folders.downloads,
            folders.home,
        ] {
            assert!(Path::new(&p).is_absolute());
        }
    }
}
