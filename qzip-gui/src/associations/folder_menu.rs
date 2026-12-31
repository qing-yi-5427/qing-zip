//! Explorer chooses a verb using the first item in a mixed selection. Give
//! folders their own selection-aware delegate so the two toggles stay independent.
use super::*;

const SERVER_ID: &str = "{52147F90-2800-4780-B909-A5ACD9772BC3}";
pub(super) const CLASS: &str = r"Software\Classes\CLSID\{52147F90-2800-4780-B909-A5ACD9772BC3}";
const OWNER_VALUE: &str = "QingZipExecutable";

fn entries(exe: &str) -> Result<Vec<Edit>, String> {
    let quoted = quoted_executable(exe)?;
    Ok(vec![
        edit(CLASS, OWNER_VALUE, Some(string_value(exe))),
        edit(
            format!(r"{CLASS}\LocalServer32"),
            "",
            Some(string_value(&format!(
                "{quoted} --shell-compress-folder-server"
            ))),
        ),
        edit(FOLDER_MENU, OWNER_VALUE, Some(string_value(exe))),
        edit(FOLDER_MENU, "", Some(string_value("用 qing-zip 压缩…"))),
        edit(
            FOLDER_MENU,
            "Icon",
            Some(string_value(&format!("{quoted},0"))),
        ),
        // Retain the original, quoted one-folder command for older shells.
        edit(
            format!(r"{FOLDER_MENU}\command"),
            "",
            Some(string_value(&handler_command(exe, " --compress-folder")?)),
        ),
        edit(
            format!(r"{FOLDER_MENU}\command"),
            "DelegateExecute",
            Some(string_value(SERVER_ID)),
        ),
        edit(
            FOLDER_MENU,
            "MultiSelectModel",
            Some(string_value("Player")),
        ),
    ])
}

pub(super) fn matches(reg: &dyn RegistryStore, exe: &str) -> Result<bool, String> {
    if !dispatch::matches(FOLDER_MENU, Some(CLASS), true, |key, name| {
        reg.read(key, name)
    })? {
        return Ok(false);
    }
    for item in entries(exe)? {
        if reg.read(&item.key, &item.name)? != item.value {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn enabled() -> Result<bool, String> {
    let _lock = registration_lock()?;
    matches(&Registry::user(), &executable_path()?)
}

fn plan(
    reg: &dyn RegistryStore,
    exe: &str,
    enable: bool,
    upgrade_only: bool,
) -> Result<Option<Vec<Edit>>, String> {
    let owned = reg.owns_folder_menu(&handler_command(exe, " --compress-folder")?)?;
    if (upgrade_only || !enable) && !owned {
        return Ok(None);
    }
    let owner = settings::menu_owner(reg, settings::Menu::Folder)?;
    let previous = owner.as_deref().unwrap_or(exe);
    if (!enable || upgrade_only) && previous != exe {
        return Ok(None);
    }
    verify_dispatch(reg)?;
    // The legacy folder command did not use COM. It can authorize only
    // its old verb, not an existing server without our class marker.
    if reg.read(CLASS, OWNER_VALUE)?.is_none()
        && reg.read(&format!(r"{CLASS}\LocalServer32"), "")?.is_some()
    {
        return Err("无法核对文件夹压缩处理程序的归属，已保留原注册。".into());
    }
    let mut edits = Vec::new();
    for (mut item, old) in entries(exe)?.into_iter().zip(entries(previous)?) {
        let value = reg.read(&item.key, &item.name)?;
        let legacy =
            owned && item.name == "MultiSelectModel" && value == Some(string_value("Single"));
        if value.is_some() && ((owner.is_none() && !owned) || (value != old.value && !legacy)) {
            return Err("文件夹压缩入口已被其他程序更改，未覆盖。".into());
        }
        if !enable {
            item.value = None;
        }
        item.expected = Some(value);
        edits.push(item);
    }
    if !enable {
        edits.reverse();
    }
    Ok(Some(edits))
}

fn verify_dispatch(reg: &dyn RegistryStore) -> Result<(), String> {
    if !dispatch::matches(FOLDER_MENU, Some(CLASS), true, |key, name| {
        reg.read(key, name)
    })? {
        return Err("文件夹压缩入口使用其他处理程序，已保留原注册。".into());
    }
    Ok(())
}

/// Menu opt-in is a single choice in the installer. If the second verb fails,
/// restore only fields still carrying values written by this invocation.
pub(super) fn install_both(
    reg: &dyn RegistryStore,
    exe: &str,
    files: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    install_pair(reg, exe, false, files)
}

pub(super) fn install_local(
    reg: &dyn RegistryStore,
    exe: &str,
    files: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    install_pair(reg, exe, true, files)
}

fn install_pair(
    reg: &dyn RegistryStore,
    exe: &str,
    local_only: bool,
    files: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let changes = plan(reg, exe, true, false)?.ok_or("无法核对文件夹菜单归属。")?;
    if local_only {
        setup::local_only(&changes, exe)?;
    }
    apply_then(reg, changes, None, || {
        verify_dispatch(reg)?;
        files()
    })
}

pub(super) fn update(
    reg: &dyn RegistryStore,
    exe: &str,
    enable: bool,
    upgrade_only: bool,
) -> Result<(), String> {
    let Some(edits) = plan(reg, exe, enable, upgrade_only)? else {
        return Ok(());
    };
    apply_then(reg, edits, None, || verify_dispatch(reg))?;
    if !enable {
        for path in [
            format!(r"{FOLDER_MENU}\command"),
            FOLDER_MENU.into(),
            format!(r"{CLASS}\LocalServer32"),
            CLASS.into(),
        ] {
            reg.remove_empty(&path)?;
        }
    }
    Ok(())
}

pub(crate) fn configure(enable: bool, upgrade_only: bool) -> Result<(), String> {
    let _lock = registration_lock()?;
    update(&Registry::user(), &executable_path()?, enable, upgrade_only)?;
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::associations::tests::TestRegistry;
    const EXE: &str = r"C:\Test folder\qing-zip.exe";
    #[test]
    fn upgrade_only_promotes_an_owned_legacy_single_selection() {
        let reg = &TestRegistry::new().0;
        update(reg, EXE, true, true).unwrap();
        assert!(!matches(reg, EXE).unwrap());
        let command = format!(r"{FOLDER_MENU}\command");
        let legacy = handler_command(EXE, " --compress-folder").unwrap();
        reg.write(&command, "", Some(&string_value(&legacy)))
            .unwrap();
        reg.write(
            FOLDER_MENU,
            "MultiSelectModel",
            Some(&string_value("Single")),
        )
        .unwrap();
        update(reg, EXE, true, true).unwrap();
        assert!(matches(reg, EXE).unwrap());
        assert_eq!(
            reg.read(FOLDER_MENU, "MultiSelectModel").unwrap(),
            Some(string_value("Player"))
        );
        assert_eq!(
            reg.read(&command, "DelegateExecute").unwrap(),
            Some(string_value(SERVER_ID))
        );
        reg.write(FOLDER_MENU, "Unrelated", Some(&string_value("leave")))
            .unwrap();
        update(reg, EXE, false, false).unwrap();
        assert_eq!(
            reg.read(FOLDER_MENU, "Unrelated").unwrap(),
            Some(string_value("leave"))
        );
        assert!(reg.read(CLASS, OWNER_VALUE).unwrap().is_none());
        assert!(reg.read(&command, "DelegateExecute").unwrap().is_none());
    }
    #[test]
    fn foreign_registration_and_other_installs_survive() {
        let reg = &TestRegistry::new().0;
        let other = r"D:\Portable\qing-zip.exe";
        update(reg, other, true, false).unwrap();
        update(reg, EXE, true, true).unwrap();
        update(reg, EXE, false, false).unwrap();
        assert!(matches(reg, other).unwrap());
        reg.write(
            &format!(r"{FOLDER_MENU}\command"),
            "DelegateExecute",
            Some(&string_value("other")),
        )
        .unwrap();
        assert!(update(reg, other, true, false).is_err());
        assert!(update(reg, other, false, false).is_err());
        assert!(reg.read(CLASS, OWNER_VALUE).unwrap().is_some());
    }
}
