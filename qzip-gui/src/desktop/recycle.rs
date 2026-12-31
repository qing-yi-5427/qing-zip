//! A successful shell call must be followed by evidence at the original
//! location. Nothing in this module deletes, moves or retries a file.
use super::single_archive_name;
use qzip_core::engine::{JobControl, ReviewedInput};
use std::{io, path::Path};

pub(super) struct Review<'a> {
    path: &'a Path,
    revision: &'a str,
    _pin: ReviewedInput,
}

fn checked(path: &Path, revision: &str) -> Result<ReviewedInput, String> {
    let pin = ReviewedInput::checked(path, Some(revision), &JobControl::new())?
        .ok_or("请刷新压缩包后重新确认。")?;
    if pin.is_multi_volume() {
        return Err("不能只回收其中一卷。请在资源管理器中核对整套分卷。".into());
    }
    // Also reject an individual volume name or a companion that appeared
    // after listing, even if the parser returned just the selected leaf.
    single_archive_name(path)?;
    Ok(pin)
}

impl<'a> Review<'a> {
    pub(super) fn new(path: &'a Path, revision: &'a str) -> Result<Self, String> {
        Ok(Self {
            path,
            revision,
            _pin: checked(path, revision)?,
        })
    }

    /// Keep the original handle while the shell queues its item. Recheck
    /// the complete family before yielding DELETE access to the receiver.
    pub(super) fn release(self) -> Result<(), String> {
        checked(self.path, self.revision)?;
        Ok(())
    }
}

fn require_missing(result: io::Result<()>) -> Result<(), String> {
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Ok(()) => Err("原位置仍有文件。请检查原包和回收站，未尝试永久删除。".into()),
        Err(_) => Err("无法确认原包是否已移走。请检查原位置和回收站。".into()),
    }
}

pub(super) fn confirm_removed(path: &Path) -> Result<(), String> {
    require_missing(std::fs::symlink_metadata(path).map(|_| ()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_and_worker_share_format_and_split_name_rules() {
        use crate::desktop::check_recycle_name as check;
        for name in [
            "report.ZIP",
            "report.tar.gz",
            "report.7z",
            "report.TxZ",
            "package.cbz",
            "package.rar",
            "package",
            "archive.tlz",
            "archive.zst",
        ] {
            assert!(check(Path::new(name)).is_ok());
        }
        for name in [
            "split.part001.rar",
            "split.7z.001",
            "split.Z01",
            "split.r00",
            "program.exe",
            "setup.MSI",
            "template.docx",
            "plan.VSDX",
            "diagram.vsdm",
            "stencil.vssx",
            "stencil.vssm",
            "template.vstx",
            "template.vstm",
            "publication.xps",
            "publication.OXPS",
            "app.apk",
            "package.JAR",
        ] {
            assert!(check(Path::new(name)).is_err());
        }
    }

    #[test]
    fn only_a_missing_original_confirms_the_shell_result() {
        assert!(require_missing(Ok(())).is_err());
        for kind in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::Interrupted,
            io::ErrorKind::Other,
        ] {
            assert!(require_missing(Err(kind.into())).is_err());
        }
        assert!(require_missing(Err(io::ErrorKind::NotFound.into())).is_ok());
    }

    #[test]
    fn reviewed_file_is_pinned_until_final_check_and_late_companions_block_release() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("report.zip");
        let mut zip = [0; 22];
        zip[..4].copy_from_slice(b"PK\x05\x06");
        std::fs::write(&path, zip).unwrap();
        let revision = || {
            ReviewedInput::capture(&path, &JobControl::new())
                .unwrap()
                .revision()
                .to_owned()
        };
        let first = revision();
        assert!(Review::new(&path, "").is_err());
        let held = Review::new(&path, &first).unwrap();
        assert!(std::fs::File::options().write(true).open(&path).is_err());
        held.release().unwrap();
        assert!(confirm_removed(&path).is_err());
        let source = crate::desktop::ArchiveRecycleGuard::acquire(path.to_str().unwrap()).unwrap();
        let retained = source.preservation_check();
        let replaced = source.preservation_check();
        drop(source);
        assert!(retained());

        // An ordinary same-length, same-name replacement is not the file
        // originally shown in the confirmation sheet.
        let original = temp.path().join("original.zip");
        std::fs::rename(&path, &original).unwrap();
        std::fs::write(&path, zip).unwrap();
        assert!(!replaced());
        assert!(Review::new(&path, &first).is_err());
        let current = revision();
        let held = Review::new(&path, &current).unwrap();
        std::fs::write(temp.path().join("report.z01"), b"ordinary companion").unwrap();
        assert!(held.release().is_err());
        assert_eq!(std::fs::read(&original).unwrap(), zip);
        assert_eq!(std::fs::read(&path).unwrap(), zip);
    }
}
