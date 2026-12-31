//! Read-only compatibility for plain shortcuts from older installers.
use std::{os::windows::ffi::OsStrExt, path::Path};
use windows::{
    core::Interface,
    Win32::{
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistStream, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED,
        },
        UI::Shell::{IShellLinkW, SHCreateMemStream, ShellLink, SLGP_RAWPATH},
    },
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn same_path(buffer: &[u16], expected: &Path) -> bool {
    let Some(end) = buffer.iter().position(|&u| u == 0) else {
        return false;
    };
    buffer[..end]
        .iter()
        .copied()
        .eq(expected.as_os_str().encode_wide())
}

pub(super) fn matches(owner: &Path, slot: &str, data: &[u8]) -> bool {
    let Some(folder) = owner.parent() else {
        return false;
    };
    let target = match slot {
        "start" | "desktop" => owner.to_owned(),
        "uninstall" => folder.join("Uninstall.exe"),
        _ => return false,
    };
    // Limit this fallback to simple local links. Exclude argument strings,
    // elevated execution, environment targets, advertised apps and custom icons.
    if data.len() < 76 || data.len() > super::MAX_LINK || !data.starts_with(super::HEADER) {
        return false;
    }
    let flags = u32::from_le_bytes(data[20..24].try_into().unwrap());
    if flags & !0x9b != 0 || flags & 3 != 3 {
        return false;
    }
    inspect(&target, folder, data).unwrap_or(false)
}

fn inspect(target: &Path, folder: &Path, data: &[u8]) -> windows::core::Result<bool> {
    // Inspect the bounded bytes read from the locked handle. Never resolve,
    // launch, update or reload a link by name.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Apartment;
        let Some(stream) = SHCreateMemStream(Some(data)) else {
            return Ok(false);
        };
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistStream>()?.Load(&stream)?;
        let mut path = vec![0u16; 32768];
        link.GetPath(&mut path, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        if !same_path(&path, target) || link.GetShowCmd()?.0 != 1 || link.GetHotkey()? != 0 {
            return Ok(false);
        }
        path.fill(0);
        link.GetWorkingDirectory(&mut path)?;
        if path[0] != 0 && !same_path(&path, folder) {
            return Ok(false);
        }
        path.fill(0);
        link.GetArguments(&mut path)?;
        Ok(path[0] == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{core::HSTRING, Win32::System::Com::IPersistFile};

    #[test]
    fn unrecorded_shortcuts_must_point_to_the_expected_program_without_arguments() {
        // A hosted runner's TEMP may use an 8.3 profile alias. ShellLink
        // expands that alias, while the installed GUI uses its long path.
        // Build the fixture under the crate's ignored output directory.
        let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        std::fs::create_dir_all(&parent).unwrap();
        let temp = tempfile::tempdir_in(&parent).unwrap();
        let owner = temp.path().join("qing-zip.exe");
        let uninstall = temp.path().join("Uninstall.exe");
        for path in [&owner, &uninstall] {
            std::fs::write(path, b"inert").unwrap();
        }
        let make = |target: &Path, args: &str| unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let _apartment = Apartment;
            let shell: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            shell.SetPath(&HSTRING::from(target.as_os_str())).unwrap();
            shell
                .SetWorkingDirectory(&HSTRING::from(temp.path().as_os_str()))
                .unwrap();
            if !args.is_empty() {
                shell.SetArguments(&HSTRING::from(args)).unwrap();
            }
            let file = temp.path().join("sample.lnk");
            shell
                .cast::<IPersistFile>()
                .unwrap()
                .Save(&HSTRING::from(file.as_os_str()), true)
                .unwrap();
            std::fs::read(file).unwrap()
        };
        let ordinary = make(&owner, "");
        assert!(
            matches(&owner, "start", &ordinary),
            "ShellLink flags={:#x}, inspect={:?}",
            u32::from_le_bytes(ordinary[20..24].try_into().unwrap()),
            inspect(&owner, temp.path(), &ordinary)
        );
        let reg = crate::associations::simulated::Memory::default();
        let path = temp.path().join("existing.lnk");
        let template = temp.path().join("template.lnk");
        std::fs::write(&path, &ordinary).unwrap();
        std::fs::write(&template, &ordinary).unwrap();
        use super::super::{install_checked, ownership, remove_checked, Policy};
        install_checked(&reg, &owner, "start", &path, &template, Policy::Native).unwrap();
        assert!(ownership::review(&reg, &owner, "start", &path)
            .unwrap()
            .is_none());
        assert!(!remove_checked(&reg, &owner, "start", &path, Policy::Native).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), ordinary);
        let custom = make(&owner, "--custom");
        std::fs::write(&path, &custom).unwrap();
        assert!(install_checked(&reg, &owner, "start", &path, &template, Policy::Native).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), custom);
        assert!(matches(&owner, "desktop", &ordinary));
        assert!(!matches(&owner, "uninstall", &ordinary));
        assert!(!matches(&owner, "start", &make(&owner, "--custom")));
        assert!(matches(&owner, "uninstall", &make(&uninstall, "")));
        assert!(!matches(&owner, "start", &ordinary[..40]));
        let mut elevated = ordinary;
        elevated[21] |= 0x20;
        assert!(!matches(&owner, "start", &elevated));
    }
}
