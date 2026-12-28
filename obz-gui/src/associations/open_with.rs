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
    value.eq_ignore_ascii_case(PROGID) || value.eq_ignore_ascii_case(HANDLER)
}

pub(super) fn choice_marker(selected: &BTreeSet<String>) -> Edit {
    edit(
        OWNER_KEY,
        DISABLED,
        selected.is_empty().then(|| string_value("1")),
    )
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
    reg: &Registry,
    selected: &BTreeSet<String>,
    exe: &str,
    keep_handler: bool,
) -> Result<Vec<Edit>, String> {
    let owner = string_data(reg.read(APP, APP_OWNER)?);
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
        if current != change.value {
            change.expected = Some(current);
            changes.push(change);
        }
    }
    let types = format!(r"{APP}\SupportedTypes");
    for ext in EXTENSIONS {
        let cur = reg.read(&types, ext)?;
        let empty = string_value("");
        let want = selected.contains(*ext);
        if (cur.is_some() && cur.as_ref() != Some(&empty)) || (!want && owner.is_none()) {
            continue;
        }
        let mut change = edit(&types, *ext, want.then_some(empty));
        if cur != change.value {
            change.expected = Some(cur);
            changes.push(change);
        }
    }
    if !keep_handler {
        changes.reverse();
    }
    Ok(changes)
}

pub(super) fn retire(reg: &Registry, exe: &str) -> Result<(), String> {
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
        quick_menu::remove_empty(reg, &format!("{APP}{suffix}"))?;
    }
    Ok(())
}

fn provision(reg: &Registry, exe: &str) -> Result<(), String> {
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
        return apply_edits(reg, application_edits(reg, &selected, exe, true)?, None);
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
        edits.push(choice_marker(&none));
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
