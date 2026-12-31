mod existing;
mod ownership;
use super::{RawValue, Registry};
use ownership::Policy;
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
};
use windows::{
    core::GUID,
    Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE},
        Storage::FileSystem::{
            FileDispositionInfo, GetFileInformationByHandle, SetFileInformationByHandle,
            BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_REPARSE_POINT,
            FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        },
        System::{Com::CoTaskMemFree, Registry::REG_BINARY},
        UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, SHGetKnownFolderPath, KF_FLAG_DEFAULT},
    },
};

const PRODUCT: &str = if cfg!(target_arch = "aarch64") {
    "qing-zip-arm64"
} else {
    "qing-zip"
};
// The installer creates only small shortcut templates. Never read an unbounded
// replacement on the Desktop or Start menu when deciding ownership.
const MAX_LINK: usize = 32 * 1024;
const HEADER: &[u8] = &[0x4c, 0, 0, 0, 1, 0x14, 2, 0];
const SLOTS: [&str; 3] = ["start", "uninstall", "desktop"];
fn known_folder(id: &GUID) -> Result<PathBuf, String> {
    let raw =
        unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.map_err(|e| e.to_string())?;
    let path = PathBuf::from(unsafe { OsString::from_wide(raw.as_wide()) });
    unsafe {
        CoTaskMemFree(Some(raw.0.cast()));
    }
    Ok(path)
}
fn slot_path(slot: &str) -> Result<PathBuf, String> {
    match slot {
        "start" => Ok(known_folder(&FOLDERID_Programs)?
            .join(PRODUCT)
            .join("qing-zip.lnk")),
        "uninstall" => Ok(known_folder(&FOLDERID_Programs)?
            .join(PRODUCT)
            .join("卸载.lnk")),
        "desktop" => Ok(known_folder(&FOLDERID_Desktop)?.join(format!("{PRODUCT}.lnk"))),
        _ => Err("unknown shortcut slot".into()),
    }
}
fn record_key() -> String {
    format!(r"Software\{PRODUCT}\Installer\Shortcuts")
}
fn handle(file: &File) -> HANDLE {
    HANDLE(file.as_raw_handle())
}
fn remove_file(file: &File) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    unsafe {
        SetFileInformationByHandle(
            handle(file),
            FileDispositionInfo,
            (&info as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    }?;
    Ok(())
}
fn open_options(write: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    let access = GENERIC_READ.0 | DELETE.0 | if write { GENERIC_WRITE.0 } else { 0 };
    options
        .read(true)
        .write(write)
        .access_mode(access)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .create_new(write);
    options
}
fn record(owner: &Path, link: &Path, file: &File, bytes: &[u8]) -> io::Result<RawValue> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(handle(file), &mut info) }?;
    ownership::stamp(
        owner,
        link,
        [
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        ],
        bytes,
    )
}

fn link_bytes(file: &mut File) -> Result<Option<Vec<u8>>, String> {
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file()
        || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
        || metadata.len() > MAX_LINK as u64
    {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.take(MAX_LINK as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_LINK || metadata.len() != bytes.len() as u64 {
        return Ok(None);
    }
    Ok(Some(bytes))
}

fn current_stamp(owner: &Path, link: &Path, file: &mut File) -> Result<Option<RawValue>, String> {
    let Some(bytes) = link_bytes(file)? else {
        return Ok(None);
    };
    record(owner, link, file, &bytes)
        .map(Some)
        .map_err(|e| e.to_string())
}

fn install(
    reg: &Registry,
    owner: &Path,
    slot: &str,
    link: &Path,
    template: &Path,
) -> Result<(), String> {
    install_checked(reg, owner, slot, link, template, Policy::Legacy)
}

fn install_checked(
    reg: &dyn super::RegistryStore,
    owner: &Path,
    slot: &str,
    link: &Path,
    template: &Path,
    policy: Policy,
) -> Result<(), String> {
    let previous = if policy == Policy::Native {
        ownership::review(reg, owner, slot, link)?
    } else {
        None
    };
    let mut bytes = Vec::new();
    File::open(template)
        .and_then(|f| f.take(MAX_LINK as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_LINK || !bytes.starts_with(HEADER) {
        return Err("invalid installer shortcut template".into());
    }
    let mut file = match open_options(true).open(link) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if policy == Policy::Legacy {
                return Ok(());
            }
            let mut existing = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ.0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
                .open(link)
                .map_err(|e| e.to_string())?;
            let Some(previous) = previous.as_ref() else {
                // Old installers left working links without receipts. Never claim
                // these links or grant the uninstaller permission to delete them.
                let data = link_bytes(&mut existing)?.ok_or(ownership::CONFLICT)?;
                if !existing::matches(owner, slot, &data) {
                    return Err(ownership::CONFLICT.into());
                }
                return ownership::unchanged(reg, slot, None);
            };
            return ownership::confirm(
                reg,
                slot,
                previous,
                current_stamp(owner, link, &mut existing)?.as_ref(),
            );
        }
        Err(e) => return Err(e.to_string()),
    };
    let mut publish = || -> Result<(), String> {
        file.write_all(&bytes)
            .and_then(|_| file.flush())
            .map_err(|e| e.to_string())?;
        let stamp = record(owner, link, &file, &bytes).map_err(|e| e.to_string())?;
        if policy == Policy::Native {
            return ownership::publish(reg, slot, previous.as_ref(), &stamp);
        }
        reg.write(&record_key(), slot, Some(&stamp))
    };
    if let Err(e) = publish() {
        remove_file(&file).map_err(|cleanup| format!("{e}; {cleanup}"))?;
        return Err(e);
    }
    Ok(())
}
fn remove(reg: &Registry, owner: &Path, slot: &str, link: &Path) -> Result<bool, String> {
    remove_checked(reg, owner, slot, link, Policy::Legacy)
}

fn remove_checked(
    reg: &dyn super::RegistryStore,
    owner: &Path,
    slot: &str,
    link: &Path,
    policy: Policy,
) -> Result<bool, String> {
    let stamp = match policy {
        Policy::Legacy => reg.read(&record_key(), slot)?,
        Policy::Native => ownership::review(reg, owner, slot, link)?,
    };
    let Some(stamp) = stamp else {
        return Ok(false);
    };
    let mut file = match open_options(false).open(link) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    let actual = current_stamp(owner, link, &mut file)?;
    if policy == Policy::Native {
        ownership::confirm(reg, slot, &stamp, actual.as_ref())?;
    } else if actual.as_ref() != Some(&stamp) {
        return Ok(false);
    }
    remove_file(&file).map_err(|e| e.to_string())?;
    if policy == Policy::Native {
        ownership::retire(reg, slot, &stamp)?;
    }
    Ok(true)
}
pub(crate) fn configure(args: &[OsString]) -> Option<Result<(), String>> {
    match args {
        [command, rest @ ..] if command == "--install-native-shortcut" => Some((|| {
            let [slot, template] = rest else {
                return Err("无效的快捷方式参数。".into());
            };
            super::settings::connected()?;
            let _guard = super::registration_lock()?;
            let owner = std::env::current_exe().map_err(|e| e.to_string())?;
            let slot = slot.to_str().ok_or("invalid shortcut slot")?;
            install_checked(
                &Registry::user(),
                &owner,
                slot,
                &slot_path(slot)?,
                Path::new(template),
                Policy::Native,
            )
        })()),
        [command, slot, template] if command == "--install-owned-shortcut" => Some((|| {
            let owner = std::env::current_exe().map_err(|e| e.to_string())?;
            let slot = slot.to_str().ok_or("invalid shortcut slot")?;
            install(
                &Registry::user(),
                &owner,
                slot,
                &slot_path(slot)?,
                Path::new(template),
            )
        })()),
        [command, ..] if command == "--uninstall-native-shortcuts" && args.len() != 1 => {
            Some(Err("移除快捷方式不接受其他参数。".into()))
        }
        [command]
            if command == "--uninstall-owned-shortcuts"
                || command == "--uninstall-native-shortcuts" =>
        {
            Some((|| {
                let native = command == "--uninstall-native-shortcuts";
                let _guard = if native {
                    super::settings::connected()?;
                    Some(super::registration_lock()?)
                } else {
                    None
                };
                let reg = Registry::user();
                let owner = std::env::current_exe().map_err(|e| e.to_string())?;
                let mut errors = Vec::new();
                for slot in SLOTS {
                    if let Err(error) = slot_path(slot).and_then(|path| {
                        if native {
                            remove_checked(&reg, &owner, slot, &path, Policy::Native)
                        } else {
                            remove(&reg, &owner, slot, &path)
                        }
                    }) {
                        errors.push(format!("{slot}: {error}"));
                    }
                }
                if errors.is_empty() {
                    Ok(())
                } else {
                    Err(errors.join("; "))
                }
            })())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::associations::tests::TestRegistry;

    #[test]
    fn shortcut_cleanup_checks_content_identity_install_path_and_ownership() {
        let sandbox = TestRegistry::new();
        let reg = &sandbox.0;
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("shortcut.lnk");
        let staged = dir.path().join("template.lnk");
        let installed = dir.path().join("installed.exe");
        let portable = dir.path().join("portable.exe");
        let template = [0x4c, 0, 0, 0, 1, 0x14, 2, 0, 1, 2, 3, 4].as_slice();
        std::fs::write(&staged, template).unwrap();

        std::fs::write(&link, b"user shortcut").unwrap();
        install(reg, &installed, "start", &link, &staged).unwrap();
        assert!(!remove(reg, &installed, "start", &link).unwrap());
        assert_eq!(std::fs::read(&link).unwrap(), b"user shortcut");
        std::fs::remove_file(&link).unwrap();

        install(reg, &installed, "start", &link, &staged).unwrap();
        install(reg, &installed, "start", &link, &staged).unwrap();
        assert!(!remove(reg, &portable, "start", &link).unwrap());
        assert!(remove(reg, &installed, "start", &link).unwrap());
        assert!(!link.exists());

        install(reg, &installed, "start", &link, &staged).unwrap();
        std::fs::write(&link, b"portable takeover").unwrap();
        assert!(!remove(reg, &installed, "start", &link).unwrap());
        assert_eq!(std::fs::read(&link).unwrap(), b"portable takeover");

        // Keep the original file live under a new name so the file identifier
        // cannot be recycled while testing an identical-byte replacement.
        std::fs::rename(&link, dir.path().join("old.lnk")).unwrap();
        std::fs::write(&link, template).unwrap();
        assert!(!remove(reg, &installed, "start", &link).unwrap());
    }
}
