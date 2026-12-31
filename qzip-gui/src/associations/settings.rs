//! Current-user settings used by the GPUI integration window.
//! The process mutex is recursive on Windows. Hold it across the reviewed
//! state check and the existing registration helper's own guarded edit.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Menu {
    Quick,
    KeepInitial,
    Folder,
    File,
    Open,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MenuState {
    pub previous_copy: Option<String>,
    pub enabled: bool,
    // Enabling Quick must not silently change the displayed disposition.
    pub paired: Option<bool>,
}

pub(super) fn connected() -> Result<(), String> {
    if std::env::var_os("QING_ZIP_ISOLATED").is_some() {
        return Err("隔离运行时未连接 Windows 集成。".into());
    }
    Ok(())
}

/// Metadata only. Does not open or query the registry.
pub fn formats() -> impl Iterator<Item = (&'static str, bool)> {
    EXTENSIONS
        .iter()
        .map(|ext| (*ext, open_with::COMMON.contains(ext)))
}

/// Installer verbs accept no path override. Production CLI, settings and
/// setup share a single ownership check and per-user mutex.
pub(crate) fn installer_open_menu(args: &[std::ffi::OsString]) -> Option<Result<(), String>> {
    open_switch(args).map(|requested| requested.and_then(configure_open))
}

fn open_switch(args: &[std::ffi::OsString]) -> Option<Result<bool, String>> {
    let enable = match args.first()?.to_str()? {
        "--register-open-menu" => true,
        "--unregister-open-menu" => false,
        _ => return None,
    };
    Some(if args.len() == 1 {
        Ok(enable)
    } else {
        Err("打开入口注册不接受其他参数。".into())
    })
}

fn configure_open(enable: bool) -> Result<(), String> {
    connected()?;
    qzip_core::services::shell_menu(enable, &executable_path()?)
}

pub(super) fn retire_open(exe: &str) -> Result<(), String> {
    // An unknown menu must not prevent unrelated association cleanup.
    // The explicit unregister verb reports that conflict to the installer.
    if qzip_core::services::shell_menu_enabled(exe) == Ok(true) {
        qzip_core::services::shell_menu(false, exe)?;
    }
    Ok(())
}

pub(super) fn previous_copy(
    reg: &dyn RegistryStore,
    menu: Menu,
    exe: &str,
) -> Result<Option<String>, String> {
    Ok(menu_owner(reg, menu)?.filter(|owner| owner != exe))
}

pub(super) fn menu_owner(reg: &dyn RegistryStore, menu: Menu) -> Result<Option<String>, String> {
    // A damaged file or folder verb can leave only its COM class. The edit
    // planner may repair that registration, so name its owner at confirmation.
    let roots: &[&str] = match menu {
        Menu::Quick | Menu::KeepInitial => &[quick_menu::VERB],
        Menu::File => &[file_menu::CLASS, file_menu::VERB],
        Menu::Folder => &[folder_menu::CLASS, FOLDER_MENU],
        Menu::Open => return Ok(None),
    };
    let mut previous = None;
    for root in roots {
        let Some(raw) = reg.read(root, "QingZipExecutable")? else {
            continue;
        };
        let Some(owner) = string_data(Some(raw.clone())).filter(|path| raw == string_value(path))
        else {
            return Err("此菜单归属无法确认，已保留原设置。".into());
        };
        quoted_executable(&owner)?;
        if previous.as_ref().is_some_and(|other| other != &owner) {
            return Err("右键入口的注册来自不同安装目录".into());
        }
        previous = Some(owner);
    }
    Ok(previous)
}

pub fn menu_state(menu: Menu) -> Result<MenuState, String> {
    connected()?;
    let _guard = registration_lock()?;
    let mut paired = None;
    let enabled = match menu {
        Menu::Quick | Menu::KeepInitial => {
            let settings = quick_menu::quick_extraction_settings()?;
            if menu == Menu::Quick {
                paired = Some(settings.keep_initial);
                settings.enabled
            } else {
                paired = Some(settings.enabled);
                settings.keep_initial
            }
        }
        Menu::Folder => folder_menu_enabled()?,
        Menu::File => file_menu::file_compression_menu_enabled()?,
        Menu::Open => qzip_core::services::shell_menu_enabled(&executable_path()?)?,
    };
    let previous_copy = previous_copy(&Registry::user(), menu, &executable_path()?)?;
    Ok(MenuState {
        enabled,
        paired,
        previous_copy,
    })
}

pub fn toggle_menu(menu: Menu, reviewed: MenuState) -> Result<MenuState, String> {
    connected()?;
    let _guard = registration_lock()?;
    if menu_state(menu)? != reviewed {
        return Err("右键设置已变化，请刷新后重试。".into());
    }
    let enable = !reviewed.enabled;
    match menu {
        Menu::Quick => {
            quick_menu::set_quick_extraction(Some(enable), None)?;
        }
        Menu::KeepInitial => {
            quick_menu::set_quick_extraction(None, Some(enable))?;
        }
        Menu::Folder => {
            set_folder_menu(enable)?;
        }
        Menu::File => {
            file_menu::set_file_compression_menu(enable)?;
        }
        Menu::Open => configure_open(enable)?,
    }
    let state = menu_state(menu)?;
    if state.enabled != enable {
        return Err("未能确认右键设置，请刷新后检查。".into());
    }
    Ok(state)
}

/// Opaque and inexpensive to retain in a GPUI confirmation. Exact typed
/// values are compared on the worker, even when the same extensions remain
/// selected after a different installation takes over.
#[derive(Clone, PartialEq, Eq)]
pub struct AssociationRevision {
    fields: std::sync::Arc<[Option<RawValue>]>,
    defaults: std::sync::Arc<format_handlers::Defaults>,
    icons: format_icons::Icons,
}

pub struct AssociationSnapshot {
    pub items: Vec<AssociationStatus>,
    pub revision: AssociationRevision,
    pub previous_copy: Option<String>,
}

pub fn associations() -> Result<AssociationSnapshot, String> {
    connected()?;
    let exe = executable_path()?;
    let icons = format_icons::Icons::installed(&exe);
    let _guard = registration_lock()?;
    snapshot(&Registry::user(), &exe, icons)
}

pub(super) fn snapshot(
    reg: &dyn RegistryStore,
    exe: &str,
    icons: format_icons::Icons,
) -> Result<AssociationSnapshot, String> {
    let progid = format!(r"Software\Classes\{PROGID}");
    let fields = owned_values(&progid, exe, &open_command(exe)?)
        .into_iter()
        .chain(open_with::watch(exe)?)
        .chain(format_handlers::watch(exe)?)
        .map(|entry| reg.read(&entry.key, &entry.name))
        .collect::<Result<Vec<_>, _>>()?;
    let defaults = format_handlers::Defaults::read(reg)?;
    let items = reg.statuses_at(&defaults)?;
    let previous_copy = open_with::owner(reg)?.filter(|name| name != exe);
    Ok(AssociationSnapshot {
        items,
        revision: AssociationRevision {
            fields: fields.into(),
            defaults: defaults.into(),
            icons,
        },
        previous_copy,
    })
}

/// Never let a stale draft overwrite registrations made by another copy.
pub fn save_associations(
    revision: AssociationRevision,
    reviewed: Vec<String>,
    selected: Vec<String>,
    repair: bool,
) -> Result<AssociationSnapshot, String> {
    connected()?;
    let exe = executable_path()?;
    let icons = format_icons::Icons::installed(&exe);
    let _guard = registration_lock()?;
    let reg = Registry::user();
    save_reviewed(&reg, &exe, revision, reviewed, selected, repair, icons)?;
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    snapshot(&reg, &exe, icons)
}

pub(super) fn save_reviewed(
    reg: &dyn RegistryStore,
    exe: &str,
    revision: AssociationRevision,
    reviewed: Vec<String>,
    selected: Vec<String>,
    repair: bool,
    icons: format_icons::Icons,
) -> Result<(), String> {
    let now = snapshot(reg, exe, icons)?;
    let actual = now
        .items
        .into_iter()
        .filter(|item| item.registered)
        .map(|item| item.extension)
        .collect::<BTreeSet<_>>();
    if now.revision != revision || actual != selections(reviewed)? {
        return Err("文件关联已变化，请先刷新状态，再核对所选格式。".into());
    }
    let selected = selections(selected)?;
    if repair && (actual.is_empty() || actual != selected) {
        return Err("只能修复已注册的格式。".into());
    }
    if !repair && actual == selected {
        return Err("尚未更改任何格式。".into());
    }
    let mut edits = registration::plan(reg, &selected, exe, Some((icons, repair)))?;
    edits.push(open_with::choice_marker(reg, &selected)?);
    registration::apply_reviewed(reg, edits, &revision.defaults)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installer_open_switch_never_accepts_an_executable_or_extra_argument() {
        for (key, enable) in [
            ("--register-open-menu", true),
            ("--unregister-open-menu", false),
        ] {
            assert_eq!(open_switch(&[key.into()]), Some(Ok(enable)));
            assert!(matches!(
                installer_open_menu(&[key.into(), "other.exe".into()]),
                Some(Err(_))
            ));
        }
        assert_eq!(open_switch(&[]), None);
        assert_eq!(open_switch(&["--register-quick-menu".into()]), None);
        assert_eq!(
            open_switch(&["signed.zip".into(), "--unregister-open-menu".into()]),
            None
        );
    }
    #[test]
    fn supported_formats_and_common_subset_are_static_and_unique() {
        let formats = formats().collect::<Vec<_>>();
        assert_eq!(
            formats.len(),
            formats.iter().map(|v| v.0).collect::<BTreeSet<_>>().len()
        );
        assert_eq!(
            formats.iter().filter(|v| v.1).count(),
            open_with::COMMON.len()
        );
        assert!(formats.contains(&(".zip", true)));
        assert!(formats.contains(&(".iso", false)));
        assert!(formats
            .iter()
            .all(|v| v.0.starts_with('.') && v.0 != ".exe"));
    }
}
