//! Explorer chooses a verb using the first item in a mixed selection. Give
//! folders their own selection-aware delegate so the two toggles stay independent.
use super::*;

const SERVER_ID: &str = "{52147F90-2800-4780-B909-A5ACD9772BC3}";
const CLASS: &str = r"Software\Classes\CLSID\{52147F90-2800-4780-B909-A5ACD9772BC3}";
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

fn matches(reg: &Registry, exe: &str) -> Result<bool, String> {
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

fn update(reg: &Registry, exe: &str, enable: bool, upgrade_only: bool) -> Result<(), String> {
    let owned = reg.owns_folder_menu(&handler_command(exe, " --compress-folder")?)?;
    if (upgrade_only || !enable) && !owned {
        return Ok(());
    }
    let owner = string_data(reg.read(FOLDER_MENU, OWNER_VALUE)?);
    let previous = owner.as_deref().unwrap_or(exe);
    if (!enable || upgrade_only) && previous != exe {
        return Ok(());
    }
    let mut edits = Vec::new();
    for (mut item, old) in entries(exe)?.into_iter().zip(entries(previous)?) {
        let value = reg.read(&item.key, &item.name)?;
        let legacy =
            owned && item.name == "MultiSelectModel" && value == Some(string_value("Single"));
        if value.is_some() && value != old.value && !legacy {
            return Err("文件夹压缩入口已被其他程序更改，未覆盖。".into());
        }
        if !enable {
            item.value = None;
        }
        if item.value != value {
            item.expected = Some(value);
            edits.push(item);
        }
    }
    if !enable {
        edits.reverse();
    }
    apply_edits(reg, edits, None)?;
    if !enable {
        for path in [
            format!(r"{FOLDER_MENU}\command"),
            FOLDER_MENU.into(),
            format!(r"{CLASS}\LocalServer32"),
            CLASS.into(),
        ] {
            quick_menu::remove_empty(reg, &path)?;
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
