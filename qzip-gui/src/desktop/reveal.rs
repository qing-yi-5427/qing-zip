//! Validate a file-manager request before handing it to the Windows shell.
use super::absolute;
use std::{
    fs,
    io::ErrorKind,
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::PathBuf,
    process::Command,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RevealTarget {
    File,
    Folder,
}

struct Location {
    path: PathBuf,
    kind: RevealTarget,
}

impl Location {
    fn resolve(path: &str) -> Result<Self, String> {
        let path = absolute(path)?;
        // A failed metadata lookup must never turn a file selection into a
        // request to open an arbitrary path as if it were a directory.
        let meta = fs::symlink_metadata(&path).map_err(|error| match error.kind() {
            ErrorKind::NotFound | ErrorKind::NotADirectory => {
                "原位置不存在或文件已移走，请刷新后重试。".to_owned()
            }
            ErrorKind::PermissionDenied => "无法访问原位置，请检查权限。".to_owned(),
            _ => format!("无法核对原位置。{error}"),
        })?;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("不支持符号链接或重解析点".into());
        }
        let kind = if meta.is_file() {
            RevealTarget::File
        } else if meta.is_dir() {
            RevealTarget::Folder
        } else {
            return Err("请选择普通文件或文件夹。".into());
        };
        Ok(Self { path, kind })
    }

    fn command(&self) -> Command {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut explorer = Command::new(PathBuf::from(windows).join("explorer.exe"));
        if self.kind == RevealTarget::File {
            explorer.arg("/select,");
        }
        explorer.arg(&self.path).creation_flags(0x08000000);
        explorer
    }
}

/// Isolated callers pass through the same metadata checks, including batch
/// windows. Never start a shell process while a private profile is in use.
pub fn reveal_path(path: String) -> Result<RevealTarget, String> {
    let location = Location::resolve(&path)?;
    if std::env::var_os("QING_ZIP_ISOLATED").is_none() {
        qzip_core::engine::spawn_archive_process(&mut location.command())
            .map_err(|error| format!("无法打开所在位置。{error}"))?;
    }
    Ok(location.kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn location_selects_the_file_itself_but_opens_a_folder_directly() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("中文 folder");
        fs::create_dir(&folder).unwrap();
        let file = folder.join("评审, v2.zip");
        fs::write(&file, b"location only").unwrap();
        let select = Location::resolve(file.to_str().unwrap()).unwrap();
        assert_eq!(select.kind, RevealTarget::File);
        let file_command = select.command();
        assert_eq!(
            file_command.get_args().collect::<Vec<_>>(),
            [OsStr::new("/select,"), file.as_os_str()]
        );
        let open = Location::resolve(folder.to_str().unwrap()).unwrap();
        assert_eq!(open.kind, RevealTarget::Folder);
        let folder_command = open.command();
        assert_eq!(folder_command.get_program(), file_command.get_program());
        assert_eq!(
            folder_command.get_args().collect::<Vec<_>>(),
            [folder.as_os_str()]
        );
        // Only inspect Command arguments. Never invoke the shell.
        fs::rename(&file, folder.join("moved.zip")).unwrap();
        let reason = Location::resolve(file.to_str().unwrap()).err().unwrap();
        assert!(reason.contains("原位置不存在"));
        assert!(Location::resolve("").is_err());
    }
}
