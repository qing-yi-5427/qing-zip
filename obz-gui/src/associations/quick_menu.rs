//! A per-user Explorer verb independent of the default archive handler.
use super::*;

const VERB: &str = r"Software\Classes\*\shell\qing-zip-quick-extract";
const OWNER_VALUE: &str = "QingZipExecutable";
const SETTINGS: &str = r"Software\OpenArchive\Extraction";
const KEEP: &str = "KeepInitialArchive";

#[derive(Serialize, Debug, PartialEq)]
pub struct QuickSettings {
    enabled: bool,
    keep_initial: bool,
}

fn keep_initial(reg: &Registry) -> Result<bool, String> {
    // An invalid preference must never be treated as permission to recycle.
    Ok(reg
        .read(SETTINGS, KEEP)?
        .is_some_and(|value| value != string_value("0")))
}

fn quick_command(exe: &str, keep: bool) -> Result<RawValue, String> {
    let switch = if keep {
        " --quick-extract-keep"
    } else {
        " --quick-extract"
    };
    Ok(string_value(&handler_command(exe, switch)?))
}

fn values(exe: &str, keep: bool) -> Result<Vec<Edit>, String> {
    let filter = [
        "zip", "zipx", "7z", "rar", "tar", "gz", "gzip", "bz2", "bzip2", "xz", "tgz", "tbz",
        "tbz2", "txz", "zst", "zstd", "tzst", "tlz", "001",
    ]
    .iter()
    .map(|ext| format!(r#"System.FileExtension:=".{ext}""#))
    .collect::<Vec<_>>()
    .join(" OR ");
    let label = if keep {
        "用 qing-zip 一键解压（保留原包）"
    } else {
        "用 qing-zip 一键解压（成功后回收原包）"
    };
    Ok(vec![
        edit(VERB, OWNER_VALUE, Some(string_value(exe))),
        edit(VERB, "MUIVerb", Some(string_value(label))),
        edit(
            VERB,
            "Icon",
            Some(string_value(&format!("{},0", quoted_executable(exe)?))),
        ),
        edit(VERB, "NeverDefault", Some(string_value(""))),
        edit(VERB, "MultiSelectModel", Some(string_value("Document"))),
        edit(VERB, "AppliesTo", Some(string_value(&filter))),
        edit(
            format!(r"{VERB}\command"),
            "",
            Some(quick_command(exe, keep)?),
        ),
    ])
}

fn status(reg: &Registry, exe: &str) -> Result<QuickSettings, String> {
    let keep_initial = keep_initial(reg)?;
    let mut enabled = true;
    for entry in values(exe, keep_initial)? {
        if reg.read(&entry.key, &entry.name)? != entry.value {
            enabled = false;
            break;
        }
    }
    Ok(QuickSettings {
        enabled,
        keep_initial,
    })
}

pub(super) fn remove_empty(reg: &Registry, path: &str) -> Result<(), String> {
    let path = wide(&reg.path(path))?;
    let mut handle = HKEY::default();
    let result = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            None,
            KEY_READ,
            &mut handle,
        )
    };
    if result == ERROR_FILE_NOT_FOUND || result == ERROR_PATH_NOT_FOUND {
        return Ok(());
    }
    result.ok().map_err(|e| e.to_string())?;
    let key = Key(handle);
    let (mut keys, mut values) = (0, 0);
    unsafe {
        RegQueryInfoKeyW(
            key.0,
            None,
            None,
            None,
            Some(&mut keys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        )
    }
    .ok()
    .map_err(|e| e.to_string())?;
    if keys == 0 && values == 0 {
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr())) }
            .ok()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn update(
    reg: &Registry,
    exe: &str,
    enabled: Option<bool>,
    keep: Option<bool>,
) -> Result<QuickSettings, String> {
    let before = keep_initial(reg)?;
    let after = keep.unwrap_or(before);
    let owner = string_data(reg.read(VERB, OWNER_VALUE)?);
    let owned = owner.as_deref() == Some(exe);
    let mut changes = Vec::new();
    if keep.is_some() {
        let mut change = edit(
            SETTINGS,
            KEEP,
            Some(string_value(if after { "1" } else { "0" })),
        );
        change.expected = Some(reg.read(SETTINGS, KEEP)?);
        changes.push(change);
    }
    // Only an explicit enable may move a verb to a different portable copy.
    // Keep the displayed disposition and the command in the same edit set.
    let register = enabled.unwrap_or(owned);
    if register || owned {
        let old_exe = owner.as_deref().unwrap_or(exe);
        // The shared preference may have changed in another portable copy.
        // Recognize either known disposition, never an arbitrary command.
        let command = reg.read(&format!(r"{VERB}\command"), "")?;
        let other_mode = command == Some(quick_command(old_exe, !before)?);
        let previous = values(old_exe, if other_mode { !before } else { before })?;
        for (mut entry, old) in values(exe, after)?.into_iter().zip(previous) {
            let current = reg.read(&entry.key, &entry.name)?;
            if current.is_some() && (owner.is_none() || current != old.value) {
                if !register {
                    return status(reg, exe);
                }
                return Err("此右键入口已被其他程序修改，未更改注册。".into());
            }
            if !register {
                entry.value = None;
            }
            if current != entry.value {
                entry.expected = Some(current);
                changes.push(entry);
            }
        }
        if !register {
            changes.reverse();
        }
    }
    apply_edits(reg, changes, None)?;
    if owned && !register {
        remove_empty(reg, &format!(r"{VERB}\command"))?;
        remove_empty(reg, VERB)?;
    }
    status(reg, exe)
}

#[tauri::command]
pub fn quick_extraction_settings() -> Result<QuickSettings, String> {
    let _lock = registration_lock()?;
    status(&Registry::user(), &executable_path()?)
}

#[tauri::command]
pub fn set_quick_extraction(
    enabled: Option<bool>,
    keep_initial: Option<bool>,
) -> Result<QuickSettings, String> {
    let _lock = registration_lock()?;
    let settings = update(
        &Registry::user(),
        &executable_path()?,
        enabled,
        keep_initial,
    )?;
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::associations::tests::TestRegistry;

    #[test]
    fn shell_filters_quick_verb_using_a_private_class_key() {
        use std::mem::ManuallyDrop;
        use windows::Win32::{
            System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
            UI::{Shell::*, WindowsAndMessaging::*},
        };
        let sandbox = TestRegistry::new();
        let reg = &sandbox.0;
        let exe = executable_path().unwrap();
        update(reg, &exe, Some(true), None).unwrap();
        let temp = tempfile::tempdir().unwrap();
        // Supply only our temporary class key to the Windows shell. This
        // neither registers a real association nor invokes a menu command.
        let class_path = wide(&reg.path(r"Software\Classes\*")).unwrap();
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let mut handle = HKEY::default();
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(class_path.as_ptr()),
                None,
                KEY_READ,
                &mut handle,
            )
            .ok()
            .unwrap();
            let class = Key(handle);
            for (file, expected) in [
                ("测试 file.zip", true),
                ("UPPER.7Z", true),
                ("data.rar", true),
                ("notes.txt", false),
            ] {
                let path = temp.path().join(file);
                std::fs::write(&path, b"").unwrap();
                let mut pidl = std::ptr::null_mut();
                let name = wide(path.to_str().unwrap()).unwrap();
                SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut pidl, 0, None).unwrap();
                let mut leaf = std::ptr::null_mut();
                let parent: IShellFolder = SHBindToParent(pidl, Some(&mut leaf)).unwrap();
                let folder = ILClone(pidl);
                assert!(ILRemoveLastID(Some(folder)).as_bool());
                let mut spec = DEFCONTEXTMENU {
                    pidlFolder: folder,
                    psf: ManuallyDrop::new(Some(parent)),
                    cidl: 1,
                    apidl: &mut leaf,
                    cKeys: 1,
                    aKeys: &class.0,
                    ..Default::default()
                };
                let context: IContextMenu = SHCreateDefaultContextMenu(&spec).unwrap();
                let menu = CreatePopupMenu().unwrap();
                context
                    .QueryContextMenu(menu, 0, 1, 0x6fff, CMF_NORMAL)
                    .ok()
                    .unwrap();
                let found = (0..GetMenuItemCount(Some(menu))).any(|index| {
                    let mut label = [0u16; 256];
                    let length =
                        GetMenuStringW(menu, index as u32, Some(&mut label), MF_BYPOSITION);
                    String::from_utf16_lossy(&label[..length as usize]).contains("一键解压")
                });
                DestroyMenu(menu).unwrap();
                drop(context);
                ManuallyDrop::drop(&mut spec.psf);
                ILFree(Some(folder));
                ILFree(Some(pidl));
                assert_eq!(found, expected, "{file}");
            }
            CoUninitialize();
        }
    }

    #[test]
    fn quick_verb_keeps_label_command_and_preference_in_sync() {
        let sandbox = TestRegistry::new();
        let reg = &sandbox.0;
        let exe = r"C:\Program Files\qing-zip.exe";
        let other = r"D:\portable\qing-zip.exe";
        let command = format!(r"{VERB}\command");
        assert_eq!(
            status(reg, exe).unwrap(),
            QuickSettings {
                enabled: false,
                keep_initial: false
            }
        );
        assert!(update(reg, exe, Some(true), None).unwrap().enabled);
        assert_eq!(
            string_data(reg.read(&command, "").unwrap()).unwrap(),
            r#""C:\Program Files\qing-zip.exe" --quick-extract "%1""#
        );
        assert!(string_data(reg.read(VERB, "MUIVerb").unwrap())
            .unwrap()
            .contains("回收原包"));
        let filter = string_data(reg.read(VERB, "AppliesTo").unwrap()).unwrap();
        assert!(filter.contains(".zip") && filter.contains(".rar") && !filter.contains(".exe"));
        assert!(update(reg, exe, None, Some(true)).unwrap().keep_initial);
        assert!(string_data(reg.read(&command, "").unwrap())
            .unwrap()
            .contains("--quick-extract-keep"));
        assert!(string_data(reg.read(VERB, "MUIVerb").unwrap())
            .unwrap()
            .contains("保留原包"));
        update(reg, other, Some(true), None).unwrap();
        update(reg, exe, Some(false), None).unwrap();
        assert!(status(reg, other).unwrap().enabled);
        update(reg, other, Some(false), None).unwrap();
        assert!(reg.read(&command, "").unwrap().is_none());
        assert!(status(reg, exe).unwrap().keep_initial);
    }

    #[test]
    fn quick_verb_preserves_reassigned_handlers() {
        let sandbox = TestRegistry::new();
        let reg = &sandbox.0;
        let exe = r"C:\Apps\qing-zip.exe";
        let command = format!(r"{VERB}\command");
        update(reg, exe, Some(true), None).unwrap();
        reg.write(&command, "", Some(&string_value("foreign")))
            .unwrap();
        assert!(update(reg, exe, Some(true), None).is_err());
        update(reg, exe, Some(false), None).unwrap();
        assert_eq!(
            reg.read(&command, "").unwrap(),
            Some(string_value("foreign"))
        );
    }

    #[test]
    fn quick_verb_can_be_repaired_after_another_copy_changes_the_preference() {
        let sandbox = TestRegistry::new();
        let reg = &sandbox.0;
        let exe = r"C:\Apps\qing-zip.exe";
        let other = r"D:\Portable\qing-zip.exe";
        update(reg, exe, Some(true), None).unwrap();
        let command = format!(r"{VERB}\command");
        let original = reg.read(&command, "").unwrap();
        update(reg, other, None, Some(true)).unwrap();
        assert_eq!(reg.read(&command, "").unwrap(), original);
        let repaired = update(reg, exe, Some(true), None).unwrap();
        assert!(repaired.keep_initial && repaired.enabled);
        update(reg, other, None, Some(false)).unwrap();
        update(reg, exe, Some(false), None).unwrap();
        assert!(!status(reg, exe).unwrap().enabled);
        assert!(reg.read(&command, "").unwrap().is_none());
        reg.write(SETTINGS, KEEP, Some(&string_value("broken")))
            .unwrap();
        assert!(status(reg, exe).unwrap().keep_initial);
    }
}
