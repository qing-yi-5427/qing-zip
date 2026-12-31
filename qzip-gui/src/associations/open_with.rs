//! Register Windows Open With candidates. Candidate registration must never
//! set an extension's default value or edit Explorer's per-user choice.
use super::*;

const APP: &str = r"Software\Classes\Applications\qing-zip.exe";
const HANDLER: &str = r"Applications\qing-zip.exe";
const APP_OWNER: &str = "QingZipExecutable";
const DISABLED: &str = "OpenWithDisabled";
pub(super) const COMMON: &[&str] = &[
    ".zip", ".7z", ".rar", ".zipx", ".tar", ".gz", ".gzip", ".bz2", ".bzip2", ".xz", ".tgz",
    ".tbz", ".tbz2", ".txz", ".tzst", ".tlz", ".zst", ".zstd", ".cab", ".lzh", ".lha", ".ace",
    ".egg", ".alz", ".zpaq",
];

pub(super) fn is_handler(value: &str) -> bool {
    value.eq_ignore_ascii_case(PROGID)
        || value.eq_ignore_ascii_case(HANDLER)
        || format_icons::Family::ALL
            .into_iter()
            .any(|family| value.eq_ignore_ascii_case(family.progid()))
}

pub(super) fn choice_marker(
    reg: &dyn RegistryStore,
    selected: &BTreeSet<String>,
) -> Result<Edit, String> {
    if reg
        .read(OWNER_KEY, "ManagedBy")?
        .is_some_and(|marker| marker != string_value(OWNER))
    {
        return Err("打开方式归属已变化，未覆盖。".into());
    }
    let current = reg.read(OWNER_KEY, DISABLED)?;
    if current.is_some() && current != Some(string_value("1")) {
        return Err("打开方式偏好已由其他程序更改，未覆盖。".into());
    }
    let mut change = edit(
        OWNER_KEY,
        DISABLED,
        selected.is_empty().then(|| string_value("1")),
    );
    change.expected = Some(current);
    Ok(change)
}

pub(super) fn owner(reg: &dyn RegistryStore) -> Result<Option<String>, String> {
    let Some(value) = reg.read(APP, APP_OWNER)? else {
        return Ok(None);
    };
    let exe = string_data(Some(value.clone()))
        .filter(|exe| value == string_value(exe))
        .ok_or("无法核实打开方式的归属，未覆盖。")?;
    quoted_executable(&exe)?;
    Ok(Some(exe))
}

pub(super) fn watch(exe: &str) -> Result<Vec<Edit>, String> {
    let mut keys = application_values(exe)?;
    keys.push(edit(OWNER_KEY, DISABLED, None));
    keys.extend(
        EXTENSIONS
            .iter()
            .map(|ext| edit(format!(r"{APP}\SupportedTypes"), *ext, None)),
    );
    Ok(keys)
}

fn application_values(exe: &str) -> Result<Vec<Edit>, String> {
    Ok(vec![
        edit(APP, APP_OWNER, Some(string_value(exe))),
        edit(APP, "FriendlyAppName", Some(string_value(APP_NAME))),
        edit(
            format!(r"{APP}\DefaultIcon"),
            "",
            Some(string_value(&format!("{},0", quoted_executable(exe)?))),
        ),
        edit(
            format!(r"{APP}\shell\open\command"),
            "",
            Some(string_value(&open_command(exe)?)),
        ),
    ])
}

pub(super) fn application_edits(
    reg: &dyn RegistryStore,
    selected: &BTreeSet<String>,
    exe: &str,
    keep_handler: bool,
) -> Result<Vec<Edit>, String> {
    if !dispatch::direct(reg, &format!(r"{APP}\shell\open"))? {
        return Err("此打开方式由其他程序接管，未修改关联。".into());
    }
    let owner = owner(reg)?;
    if !keep_handler && owner.as_deref() != Some(exe) {
        return Ok(Vec::new());
    }
    let mut changes = Vec::new();
    let old = application_values(owner.as_deref().unwrap_or(exe))?;
    for (mut change, previous) in application_values(exe)?.into_iter().zip(old) {
        let current = reg.read(&change.key, &change.name)?;
        // Do not adopt another executable's registration merely because its
        // file name is the same. Windows may already know our exact command.
        if current.is_some() && current != previous.value {
            return Err("此「打开方式」入口已被其他程序更改，未覆盖。".into());
        }
        if !keep_handler {
            change.value = None;
        }
        change.expected = Some(current);
        changes.push(change);
    }
    let types = format!(r"{APP}\SupportedTypes");
    for ext in EXTENSIONS {
        let cur = reg.read(&types, ext)?;
        let empty = string_value("");
        let want = selected.contains(*ext);
        if want && cur.is_some() && cur.as_ref() != Some(&empty) {
            return Err(format!("“打开方式”中的 {ext} 已由其他程序更改，未覆盖。"));
        }
        if (cur.is_some() && cur.as_ref() != Some(&empty)) || (!want && owner.is_none()) {
            continue;
        }
        let mut change = edit(&types, *ext, want.then_some(empty));
        change.expected = Some(cur);
        changes.push(change);
    }
    if !keep_handler {
        changes.reverse();
    }
    Ok(changes)
}

pub(super) fn retire(reg: &dyn RegistryStore, exe: &str) -> Result<(), String> {
    if reg.read(APP, APP_OWNER)? != Some(string_value(exe))
        || reg.read(&format!(r"{APP}\shell\open\command"), "")?
            != Some(string_value(&open_command(exe)?))
    {
        return Ok(());
    }
    let edits = application_edits(reg, &BTreeSet::new(), exe, false)?;
    apply_edits(reg, edits, None)?;
    for suffix in [
        r"\SupportedTypes",
        r"\DefaultIcon",
        r"\shell\open\command",
        r"\shell\open",
        r"\shell",
        "",
    ] {
        reg.remove_empty(&format!("{APP}{suffix}"))?;
    }
    Ok(())
}

/// Native Setup distinguishes a deliberate opt-out from a skipped or
/// incomplete installation. Never use the settings UI's takeover semantics.
pub(super) fn provision_native(reg: &dyn RegistryStore, exe: &str) -> Result<(), String> {
    let conflict = "未能确认此副本的打开方式，已保留原设置。请在应用设置中核对。";
    match reg.read(OWNER_KEY, DISABLED)? {
        Some(choice) if choice == string_value("1") => return Ok(()),
        Some(_) => return Err(conflict.into()),
        None => {}
    }
    let application = owner(reg)?;
    let marker = reg.read(OWNER_KEY, "ManagedBy")?;
    let handler = registration::handler(reg)?;
    let existing = application.is_some() || marker.is_some() || handler.is_some();
    let defaults = format_handlers::Defaults::read(reg)?;
    let selected = if existing {
        if application.as_deref().is_some_and(|path| path != exe)
            || marker != Some(string_value(OWNER))
            || handler.as_deref() != Some(exe)
            || !reg.advertised()?
        {
            return Err(conflict.into());
        }
        reg.statuses_at(&defaults)?
            .into_iter()
            .filter(|e| e.registered)
            .map(|e| e.extension)
            .collect()
    } else {
        selections(COMMON.iter().map(|s| s.to_string()).collect())?
    };
    if selected.is_empty() {
        return Err(conflict.into());
    }
    let mut plan = registration_edits(reg, &selected, exe)?;
    // Check the complete plan, including damaged candidates no longer
    // counted by statuses_at. On upgrade only add missing application fields.
    for entry in &plan {
        if entry.expected.as_ref() == Some(&entry.value) {
            continue;
        }
        let app_field = matches!(
            entry.key.strip_prefix(APP),
            Some("" | r"\SupportedTypes" | r"\DefaultIcon" | r"\shell\open\command")
        );
        if entry.expected != Some(None) || entry.value.is_none() || existing && !app_field {
            return Err(conflict.into());
        }
    }
    let mut opt_out = edit(OWNER_KEY, DISABLED, None);
    opt_out.expected = Some(None);
    plan.push(opt_out);
    registration::apply_reviewed(reg, plan, &defaults)
}

pub(super) fn provision(reg: &dyn RegistryStore, exe: &str) -> Result<(), String> {
    if reg.read(OWNER_KEY, DISABLED)?.is_some() {
        return Ok(());
    }
    let owner = reg.read(OWNER_KEY, "ManagedBy")?;
    let current = reg.read(
        &format!(r"Software\Classes\{PROGID}\shell\open\command"),
        "",
    )?;
    let app_owner = reg.read(APP, APP_OWNER)?;
    if app_owner.is_some() && app_owner != Some(string_value(exe)) {
        return Ok(());
    }
    if owner.is_some() || current.is_some() {
        // Preserve both explicit deselections and the owner of a portable copy.
        if owner != Some(string_value(OWNER)) || current != Some(string_value(&open_command(exe)?))
        {
            return Ok(());
        }
        let selected = reg
            .statuses()?
            .into_iter()
            .filter(|e| e.registered)
            .map(|e| e.extension)
            .collect();
        // Setup may add a missing application entry for a verified choice.
        // Incomplete or externally customized candidates are not a request to
        // delete their SupportedTypes entries during an unattended upgrade.
        if !reg.advertised()? || registration::handler(reg)?.as_deref() != Some(exe) {
            return Ok(());
        }
        let mut additions = application_edits(reg, &selected, exe, true)?;
        additions.retain(|e| e.value.is_some());
        return apply_edits(reg, additions, None);
    }
    let common = selections(COMMON.iter().map(|s| s.to_string()).collect())?;
    apply_edits(reg, registration_edits(reg, &common, exe)?, None)
}

pub(crate) fn install() -> Result<(), String> {
    let _guard = registration_lock()?;
    provision(&Registry::user(), &executable_path()?)?;
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::associations::tests::TestRegistry;
    const EXE: &str = r"C:\My Apps\qing-zip.exe";

    #[test]
    fn installation_registers_recommended_handlers_without_setting_defaults() {
        let reg = &TestRegistry::new().0;
        let choice = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.zip\UserChoice";
        reg.write(choice, "ProgId", Some(&string_value("Other.App")))
            .unwrap();
        reg.write(
            r"Software\Classes\.rar",
            "",
            Some(&string_value("Other.Rar")),
        )
        .unwrap();
        provision(reg, EXE).unwrap();
        let entries = reg.statuses().unwrap();
        assert_eq!(
            entries.iter().filter(|e| e.registered).count(),
            COMMON.len()
        );
        for ext in COMMON {
            assert!(entries
                .iter()
                .any(|e| e.extension == *ext && e.registered && !e.is_default));
            assert_eq!(
                reg.read(&format!(r"{APP}\SupportedTypes"), ext).unwrap(),
                Some(string_value(""))
            );
        }
        assert_eq!(
            reg.read(&format!(r"{APP}\shell\open\command"), "").unwrap(),
            Some(string_value(&open_command(EXE).unwrap()))
        );
        assert_eq!(reg.default_progid(".zip").unwrap().unwrap(), "Other.App");
        assert_eq!(reg.default_progid(".rar").unwrap().unwrap(), "Other.Rar");
        assert_eq!(reg.read(r"Software\Classes\.7z", "").unwrap(), None);
        assert_eq!(
            reg.read(&format!(r"{APP}\SupportedTypes"), ".txt").unwrap(),
            None
        );
    }

    #[test]
    fn upgrade_repairs_legacy_registration_and_keeps_disabled_formats() {
        let reg = &TestRegistry::new().0;
        let chosen = selections(vec![".7z".into()]).unwrap();
        apply_edits(reg, registration_edits(reg, &chosen, EXE).unwrap(), None).unwrap();
        retire(reg, EXE).unwrap();
        provision(reg, EXE).unwrap();
        assert_eq!(
            reg.read(&format!(r"{APP}\SupportedTypes"), ".7z").unwrap(),
            Some(string_value(""))
        );
        assert_eq!(
            reg.read(&format!(r"{APP}\SupportedTypes"), ".zip").unwrap(),
            None
        );
        let none = BTreeSet::new();
        let mut edits = registration_edits(reg, &none, EXE).unwrap();
        edits.push(choice_marker(reg, &none).unwrap());
        apply_edits(reg, edits, None).unwrap();
        provision(reg, EXE).unwrap();
        assert!(!reg.advertised().unwrap());
        assert!(reg.read(APP, APP_OWNER).unwrap().is_none());
    }

    #[test]
    fn installer_does_not_take_over_another_copy_or_a_changed_command() {
        let reg = &TestRegistry::new().0;
        provision(reg, EXE).unwrap();
        provision(reg, r"D:\portable\qing-zip.exe").unwrap();
        assert_eq!(reg.read(APP, APP_OWNER).unwrap(), Some(string_value(EXE)));
        let path = format!(r"{APP}\shell\open\command");
        reg.write(&path, "", Some(&string_value("external command")))
            .unwrap();
        assert!(provision(reg, EXE).is_err());
        retire(reg, EXE).unwrap();
        assert_eq!(
            reg.read(&path, "").unwrap(),
            Some(string_value("external command"))
        );
    }
}
