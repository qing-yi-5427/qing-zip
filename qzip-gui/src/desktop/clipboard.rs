//! Ownership for GPUI copy operations. A rejected admission or abandoned
//! window drops its export without requiring a callback into the view.
use super::*;
use qzip_core::engine::created_output::PinnedCopy;
use std::sync::{Arc, OnceLock};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// Stamp asynchronous offers before preparing them. Isolated profiles
/// never capture a stamp and cannot submit an offer to the shell.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ClipboardSequence(u32);

impl ClipboardSequence {
    pub fn capture(hwnd: isize) -> Result<Self, String> {
        clipboard_owner(hwnd)?;
        Self::from_number(unsafe { GetClipboardSequenceNumber() })
    }

    fn from_number(number: u32) -> Result<Self, String> {
        if number == 0 {
            return Err("无法确认剪贴板状态，请稍后再试。".into());
        }
        Ok(Self(number))
    }

    pub(super) fn verify(self, number: u32) -> Result<(), String> {
        if Self::from_number(number)? != self {
            return Err("剪贴板已有新内容，本次复制未覆盖它。".into());
        }
        Ok(())
    }
}

/// Encode away from the window thread and allocate before opening the
/// clipboard. CF_UNICODETEXT does not accept embedded nulls.
pub struct ClipboardText(Vec<u8>);

impl ClipboardText {
    pub fn new(text: &str) -> Result<Self, String> {
        if text.contains('\0') {
            return Err("文本包含空字符，无法完整复制。".into());
        }
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(text.len().saturating_add(1).saturating_mul(2))
            .map_err(|_| "复制内容过大，请分段选择。")?;
        for unit in text.encode_utf16().chain(Some(0)) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        Ok(Self(bytes))
    }

    pub fn publish(self, hwnd: isize, expected: ClipboardSequence) -> Result<(), String> {
        let owner = clipboard_owner(hwnd)?;
        let data = Memory::from_bytes(&self.0)?;
        let _clip = Clipboard::replace(owner, Some(expected))?;
        data.publish(CF_UNICODETEXT.0 as u32)
    }
}

/// An Explorer copy of existing, confirmed archive outputs. Unlike extracted
/// members these files are owned by the user, never an expiring export.
/// Keep both the encoded offer and its exact read pins until publication.
pub struct CreatedFiles {
    _pins: PinnedCopy,
    data: LocalFiles,
}

/// The isolated profile keeps only a private DROPFILES snapshot. After the
/// copy, file paths have ordinary Explorer semantics in either environment.
#[derive(Clone)]
pub struct LocalFiles(Arc<[u8]>);

impl LocalFiles {
    pub fn read_private(&self) -> Result<Vec<String>, String> {
        let mem = Memory::from_bytes(&self.0)?;
        checked_paths(decode_file_list(mem.0)?)
    }
}

impl CreatedFiles {
    /// Preflight before hashing. The pinned absolute paths are checked again in prepare.
    pub fn check_capacity(paths: &[String]) -> Result<(), String> {
        check_file_drop_capacity(paths).map(|_| ())
    }

    pub fn prepare(pins: PinnedCopy) -> Result<Self, String> {
        // The engine owns the numeric volume order. Never scan the folder,
        // sort by name or drop a single path to make the payload fit.
        let data = LocalFiles(drop_payload(pins.paths())?.into());
        Ok(Self { _pins: pins, data })
    }

    pub fn snapshot(&self) -> LocalFiles {
        self.data.clone()
    }

    /// Only contention before acquiring the clipboard permits a later retry.
    pub fn try_publish(&self, hwnd: isize, expected: ClipboardSequence) -> Result<bool, String> {
        let owner = clipboard_owner(hwnd)?;
        publish_drop_with(&self.data.0, None, || {
            match unsafe { OpenClipboard(Some(owner)) } {
                Ok(()) => Clipboard.clear(Some(expected)).map(Some),
                Err(e) if clipboard_busy(e.code()) => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        })
    }
}

fn clipboard_busy(code: windows::core::HRESULT) -> bool {
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_BUSY};
    code == ERROR_ACCESS_DENIED.to_hresult() || code == ERROR_BUSY.to_hresult()
}

pub struct ClipboardSelection {
    // Drop the read pin before the directory attempts cleanup.
    ready: OnceLock<Ready>,
    directory: ClipboardExport,
    requested: Vec<String>,
    destination: String,
}
struct Ready {
    _pin: File,
    payload: Vec<u8>,
}

impl ClipboardSelection {
    pub fn new(members: &[String]) -> Result<Self, String> {
        let directory = ClipboardExport::create()?;
        let destination = directory
            .path()
            .to_str()
            .ok_or("临时目录编码无效")?
            .to_owned();
        let requested = export_paths(directory.path(), members)?;
        Ok(Self {
            ready: OnceLock::new(),
            directory,
            requested,
            destination,
        })
    }

    pub fn destination(&self) -> &str {
        &self.destination
    }

    /// Run only after a complete extraction. Filesystem checks run off the
    /// UI thread, and the checked root stays pinned through publication.
    pub fn verify(&self) -> Result<(), String> {
        let pin = self.directory.pin_for_read()?;
        let paths = checked_export_paths(self.directory.path(), self.requested.clone())?;
        let payload = drop_payload(&paths)?;
        self.ready
            .set(Ready { _pin: pin, payload })
            .map_err(|_| "不能重复提交同一组选区。".to_string())
    }

    fn ready(&self) -> Result<&Ready, String> {
        self.ready
            .get()
            .ok_or_else(|| "文件尚未通过导出核对。".into())
    }

    pub fn require_verified(&self) -> Result<(), String> {
        self.ready().map(|_| ())
    }

    pub fn publish(&self, hwnd: isize, expected: ClipboardSequence) -> Result<(), String> {
        let ready = self.ready()?;
        let owner = clipboard_owner(hwnd)?;
        publish_drop(owner, &ready.payload, Some(&self.directory), Some(expected))
    }

    /// Decode a private drop buffer without checking or touching the system
    /// clipboard. This follows the same framing and Windows UTF-16 API.
    pub fn read_private(&self) -> Result<Vec<String>, String> {
        let mem = Memory::from_bytes(&self.ready()?.payload)?;
        let paths = decode_file_list(mem.0)?;
        checked_export_paths(self.directory.path(), paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn created_file_capacity_rejects_oversized_groups_before_hashing() {
        assert!(CreatedFiles::check_capacity(&[]).is_err());
        let paths = vec!["a".repeat(16_383); 64];
        assert!(CreatedFiles::check_capacity(&paths[..63]).is_ok());
        assert!(CreatedFiles::check_capacity(&paths).is_err());
    }

    #[test]
    fn created_file_offer_retries_only_before_open() {
        use windows::Win32::Foundation::{
            ERROR_ACCESS_DENIED, ERROR_BUSY, ERROR_INVALID_WINDOW_HANDLE,
        };
        assert!(clipboard_busy(ERROR_ACCESS_DENIED.to_hresult()));
        assert!(clipboard_busy(ERROR_BUSY.to_hresult()));
        assert!(!clipboard_busy(ERROR_INVALID_WINDOW_HANDLE.to_hresult()));
        assert_eq!(commit_drop(None::<()>, || panic!(), || panic!()), Ok(false));
        let failed = commit_drop(Some(()), || Err("write".into()), || panic!());
        assert_eq!(failed, Err("write".into()));
        assert_eq!(commit_drop(Some(()), || Ok(()), || Ok(())), Ok(true));
    }

    #[test]
    fn file_offer_reports_committed_list_when_drop_effect_fails() {
        let committed = std::cell::Cell::new(false);
        let result = commit_drop(
            Some(()),
            || {
                committed.set(true);
                Ok(())
            },
            || {
                assert!(committed.get());
                Err("effect".into())
            },
        );
        assert_eq!(result.unwrap_err(), "已复制文件列表，但无法指定复制方式。effect");
    }

    #[test]
    fn delayed_clipboard_offer_rejects_unavailable_or_replaced_contents() {
        assert!(ClipboardSequence::from_number(0).is_err());
        let expected = ClipboardSequence::from_number(9).unwrap();
        assert!(expected.verify(9).is_ok());
        assert!(expected.verify(0).is_err());
        assert!(expected.verify(10).unwrap_err().contains("未覆盖"));
        assert!(expected.verify(8).is_err());
    }

    #[test]
    fn delayed_clipboard_text_preserves_utf16_and_rejects_truncation() {
        for text in ["", "文本\r\n第二行\t🐾", "a / b\nc"] {
            let bytes = ClipboardText::new(text).unwrap().0;
            let units: Vec<_> = bytes
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect();
            assert_eq!(units.last(), Some(&0));
            assert_eq!(String::from_utf16(&units[..units.len() - 1]).unwrap(), text);
        }
        assert!(ClipboardText::new("before\0after").is_err());
    }
    fn removed(path: &Path) {
        let until = Instant::now() + Duration::from_secs(3);
        while path.exists() {
            assert!(
                Instant::now() < until,
                "Abandoned copy kept its staging directory"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    #[test]
    fn unsubmitted_and_incomplete_selections_release_their_private_outputs() {
        let one = String::from("中文 file.txt");
        let members = [one.clone(), "two".into()];
        let empty = ClipboardSelection::new(&members).unwrap();
        let first = PathBuf::from(empty.destination());
        assert!(empty.read_private().is_err());
        drop(empty);
        removed(&first);
        let incomplete = ClipboardSelection::new(&members).unwrap();
        let second = PathBuf::from(incomplete.destination());
        fs::write(second.join(&one), b"private").unwrap();
        assert!(incomplete.verify().is_err());
        assert!(incomplete.read_private().is_err());
        drop(incomplete);
        removed(&second);
    }
    #[test]
    fn private_copy_roundtrips_unicode_and_directories_without_system_clipboard() {
        let members = ["中文 file.txt".into(), "folder".into()];
        let export = ClipboardSelection::new(&members).unwrap();
        let root = PathBuf::from(export.destination());
        fs::write(root.join(&members[0]), b"copied bytes").unwrap();
        fs::create_dir(root.join(&members[1])).unwrap();
        export.verify().unwrap();
        assert!(export.verify().is_err());
        let paths = export.read_private().unwrap();
        assert_eq!(paths.len(), 2);
        for (i, path) in paths.iter().enumerate() {
            assert_eq!(
                Path::new(path).canonicalize().unwrap(),
                root.join(&members[i]).canonicalize().unwrap()
            );
        }
        assert_eq!(fs::read(&paths[0]).unwrap(), b"copied bytes");
        assert!(Path::new(&paths[1]).is_dir());
        drop(export);
        removed(&root);
    }
}
