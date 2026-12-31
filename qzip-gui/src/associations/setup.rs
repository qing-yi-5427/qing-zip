//! Native setup offers a group of menu entries, without the application's
//! previous-copy or recycle confirmation. Its scope must therefore be narrower
//! than a reviewed transfer in Settings. Legacy installer verbs are unchanged.
use super::*;
use settings::Menu;
use std::ffi::OsString;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Choice {
    OpenWith,
    Compression,
    Quick,
    UpgradeQuick,
}

fn switch(args: &[OsString]) -> Option<Result<Choice, String>> {
    let choice = match args.first()?.to_str()? {
        "--install-native-open-with" => Choice::OpenWith,
        "--install-compression-menus" => Choice::Compression,
        "--install-quick-menu" => Choice::Quick,
        "--upgrade-native-quick-menu" => Choice::UpgradeQuick,
        _ => return None,
    };
    Some(if args.len() == 1 {
        Ok(choice)
    } else {
        Err("安装菜单入口不接受其他参数。".into())
    })
}

pub(crate) fn action(args: &[OsString]) -> Option<Result<(), String>> {
    switch(args).map(|choice| choice.and_then(install))
}

fn install(choice: Choice) -> Result<(), String> {
    settings::connected()?;
    let _lock = registration_lock()?;
    let reg = Registry::user();
    let exe = executable_path()?;
    provision(&reg, &exe, choice, || {
        if !file_menu::enabled_for(&reg, &exe)? {
            file_menu::install_local(&reg, &exe)?;
        }
        Ok(())
    })?;
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(())
}

pub(super) fn provision(
    reg: &dyn RegistryStore,
    exe: &str,
    choice: Choice,
    files: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let check_owner = |menu| {
        if settings::previous_copy(reg, menu, exe)?.is_some() {
            return Err("右键入口属于另一份程序。如需改用此副本，请在应用设置中确认。".to_owned());
        }
        Ok(())
    };
    match choice {
        Choice::OpenWith => open_with::provision_native(reg, exe)?,
        Choice::UpgradeQuick => quick_menu::upgrade_legacy_default(reg, exe)?,
        Choice::Compression => {
            check_owner(Menu::File)?;
            check_owner(Menu::Folder)?;
            folder_menu::install_local(reg, exe, || {
                check_owner(Menu::File)?;
                files()?;
                if !file_menu::enabled_for(reg, exe)? {
                    return Err("未能确认右键压缩入口，请在应用设置中检查。".into());
                }
                Ok(())
            })?;
        }
        Choice::Quick => {
            check_owner(Menu::Quick)?;
            let settings = quick_menu::status(reg, exe)?;
            if settings.enabled {
                // This copy already has the exact command and disposition.
                return Ok(());
            }
            if !settings.keep_initial {
                return Err("未启用会回收原包的一键解压入口。请在应用设置中确认。".into());
            }
            let confirmed = quick_menu::install_keep(reg, exe)?;
            if !confirmed.enabled || !confirmed.keep_initial {
                return Err("未能确认一键解压入口，请在应用设置中检查。".into());
            }
        }
    }
    Ok(())
}

/// The first inspection is useful to avoid touching either half of a pair.
/// Check the actual write plan as well, including the transaction snapshot.
pub(super) fn local_only(entries: &[Edit], exe: &str) -> Result<(), String> {
    let owner = string_value(exe);
    for entry in entries
        .iter()
        .filter(|entry| entry.name == "QingZipExecutable")
    {
        match &entry.expected {
            Some(None) => {}
            Some(Some(previous)) if previous == &owner => {}
            _ => return Err("菜单归属已变化，请在应用设置中确认。".into()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_install_switches_accept_no_paths_or_extra_switches() {
        for (name, expected) in [
            ("--install-native-open-with", Choice::OpenWith),
            ("--install-compression-menus", Choice::Compression),
            ("--install-quick-menu", Choice::Quick),
            ("--upgrade-native-quick-menu", Choice::UpgradeQuick),
        ] {
            assert_eq!(switch(&[name.into()]), Some(Ok(expected)));
            for extra in ["other.exe", "--quick-extract", ""] {
                assert!(matches!(switch(&[name.into(), extra.into()]), Some(Err(_))));
            }
        }
        for existing in [
            "--register-compression-menus",
            "--register-quick-menu",
            "--install-open-with",
        ] {
            assert_eq!(switch(&[existing.into()]), None);
        }
        assert_eq!(switch(&[]), None);
    }
}
