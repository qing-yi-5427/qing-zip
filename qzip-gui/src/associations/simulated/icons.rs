//! Pure registry model. The supplied artwork availability is already verified;
//! this suite does not read or create any icons, files or Windows keys.
use super::*;
use crate::associations::format_icons::{Family, Icons};

fn save(
    reg: &Memory,
    exe: &str,
    selected: &[&str],
    icons: Icons,
    repair: bool,
) -> Result<(), String> {
    let snapshot = settings::snapshot(reg, exe, icons)?;
    let previous = snapshot
        .items
        .into_iter()
        .filter(|s| s.registered)
        .map(|s| s.extension)
        .collect();
    let requested = selected.iter().map(|ext| ext.to_string()).collect();
    settings::save_reviewed(
        reg,
        exe,
        snapshot.revision,
        previous,
        requested,
        repair,
        icons,
    )
}

fn class(kind: Family) -> String {
    format!(r"Software\Classes\{}", kind.progid())
}

fn icon(kind: Family) -> String {
    format!(r"{}\DefaultIcon", class(kind))
}

fn assert_candidate(reg: &Memory, ext: &str, expected: &str) {
    let key = format!(r"Software\Classes\{ext}\OpenWithProgids");
    let capability = format!(r"{CAPABILITIES}\FileAssociations");
    assert_eq!(
        reg.read(&capability, ext).unwrap(),
        Some(string_value(expected))
    );
    for progid in [PROGID, Family::for_extension(ext).progid()] {
        let value = RawValue {
            kind: REG_NONE,
            data: vec![],
        };
        assert_eq!(
            reg.read(&key, progid).unwrap(),
            (progid == expected).then_some(value)
        );
    }
    let statuses = reg.statuses().unwrap();
    assert!(statuses.iter().any(|s| s.extension == ext && s.registered));
}

#[test]
fn existing_candidates_change_family_only_on_explicit_repair() {
    let reg = base();
    let all = [".zip", ".rar", ".7z", ".tar", ".cab", ".zipx"];
    save(&reg, EXE, &all, Icons::all(), false).unwrap();
    for ext in [".zip", ".rar"] {
        assert_candidate(&reg, ext, PROGID);
    }
    for ext in [".7z", ".tar", ".cab", ".zipx"] {
        assert_candidate(&reg, ext, Family::for_extension(ext).progid());
    }
    save(&reg, EXE, &all, Icons::all(), true).unwrap();
    for ext in all {
        let kind = Family::for_extension(ext);
        assert_candidate(&reg, ext, kind.progid());
        assert_eq!(
            reg.read(&icon(kind), "").unwrap(),
            Some(string_value(&kind.icon(EXE).unwrap()))
        );
    }
    let before = reg.0.borrow().clone();
    open_with::provision(&reg, EXE).unwrap();
    open_with::provision(&reg, OTHER).unwrap();
    assert_eq!(*reg.0.borrow(), before);
    save(&reg, EXE, &[".zipx"], Icons::all(), false).unwrap();
    assert_candidate(&reg, ".zipx", Family::Zip.progid());
    assert_eq!(reg.read(&icon(Family::Rar), "").unwrap(), None);
}

#[test]
fn windows_choices_and_masked_defaults_survive_repair_and_removal() {
    let reg = base();
    let choices = [
        (CHOICE, "ProgId", "Other.App"),
        (CHOICE, "Hash", "user-choice"),
        (r"Software\Classes\.zip", "", PROGID),
        (r"Software\Classes\.rar", "", r"Applications\qing-zip.exe"),
    ];
    for (key, name, value) in choices {
        reg.write(key, name, Some(&string_value(value))).unwrap();
    }
    save(&reg, EXE, &[".zip", ".rar"], Icons::all(), true).unwrap();
    for ext in [".zip", ".rar"] {
        assert_candidate(&reg, ext, PROGID);
    }
    save(&reg, EXE, &[".zip", ".rar", ".7z"], Icons::all(), false).unwrap();
    let typed = r"Software\Classes\.7z";
    let value = string_value(Family::SevenZip.progid());
    reg.write(typed, "", Some(&value)).unwrap();
    save(&reg, EXE, &[], Icons::all(), false).unwrap();
    for (key, name, value) in choices {
        assert_eq!(reg.read(key, name).unwrap(), Some(string_value(value)));
    }
    assert_eq!(reg.read(typed, "").unwrap(), Some(value));
    assert_eq!(registration::handler(&reg).unwrap().as_deref(), Some(EXE));
    assert_eq!(open_with::owner(&reg).unwrap().as_deref(), Some(EXE));
    assert_eq!(
        reg.read(&icon(Family::SevenZip), "").unwrap(),
        Some(string_value(&Family::SevenZip.icon(EXE).unwrap()))
    );
    assert!(reg.statuses().unwrap().iter().all(|s| !s.registered));
    let before = reg.0.borrow().clone();
    open_with::provision(&reg, EXE).unwrap();
    assert_eq!(*reg.0.borrow(), before);
}

#[test]
fn absent_assets_fall_back_and_an_inventory_change_expires_the_review() {
    let reg = Memory::default();
    let before = settings::snapshot(&reg, EXE, Icons::all()).unwrap();
    assert!(settings::save_reviewed(
        &reg,
        EXE,
        before.revision,
        vec![],
        vec![".zip".into()],
        false,
        Icons::default()
    )
    .unwrap_err()
    .contains("刷新"));
    assert!(reg.0.borrow().is_empty());
    save(&reg, EXE, &[".zip"], Icons::default(), false).unwrap();
    assert_candidate(&reg, ".zip", PROGID);
    save(&reg, EXE, &[".zip"], Icons::all(), true).unwrap();
    save(&reg, EXE, &[".zip"], Icons::default(), true).unwrap();
    assert_candidate(&reg, ".zip", Family::Zip.progid());
    assert_eq!(
        reg.read(&icon(Family::Zip), "").unwrap(),
        Some(string_value(&format!("\"{EXE}\",0")))
    );
    save(&reg, EXE, &[".zip"], Icons::all(), true).unwrap();
    assert_eq!(
        reg.read(&icon(Family::Zip), "").unwrap(),
        Some(string_value(&Family::Zip.icon(EXE).unwrap()))
    );
}

#[test]
fn conflicting_icon_owner_or_command_is_never_claimed_or_repaired_over() {
    let root = class(Family::Zip);
    for (key, name, value) in [
        (root.clone(), "QingZipExecutable", OTHER),
        (icon(Family::Zip), "", "my icon"),
        (format!(r"{root}\shell\open\command"), "", "another command"),
        (
            format!(r"{root}\shell\open\command"),
            "DelegateExecute",
            "other handler",
        ),
        (
            format!(r"{root}\shell\open"),
            "ExplorerCommandHandler",
            "other handler",
        ),
    ] {
        let reg = Memory::default();
        save(&reg, EXE, &[".zip"], Icons::all(), false).unwrap();
        reg.write(&key, name, Some(&string_value(value))).unwrap();
        let before = reg.0.borrow().clone();
        assert!(save(&reg, EXE, &[".zip", ".rar"], Icons::all(), false).is_err());
        assert_eq!(*reg.0.borrow(), before);
    }
}

#[test]
fn portable_handoff_rewrites_its_own_paths_and_rolls_back_on_each_failure() {
    let reg = Memory::default();
    save(&reg, EXE, &[".zip", ".tar"], Icons::all(), false).unwrap();
    let selected = selections(vec![".zip".into(), ".rar".into()]).unwrap();
    let before = reg.0.borrow().clone();
    let edits = registration::plan(&reg, &selected, OTHER, Some((Icons::all(), false))).unwrap();
    for index in 0..edits.len() {
        assert!(apply_edits(&reg, edits.clone(), Some(index)).is_err());
        assert_eq!(*reg.0.borrow(), before, "edit {index}");
    }
    apply_edits(&reg, edits, None).unwrap();
    for kind in [Family::Zip, Family::Rar] {
        assert_eq!(
            reg.read(&icon(kind), "").unwrap(),
            Some(string_value(&kind.icon(OTHER).unwrap()))
        );
        assert_eq!(
            reg.read(&class(kind), "QingZipExecutable").unwrap(),
            Some(string_value(OTHER))
        );
    }
    assert_eq!(reg.read(&icon(Family::Tar), "").unwrap(), None);
    assert_eq!(registration::handler(&reg).unwrap().as_deref(), Some(OTHER));
}

#[test]
fn uninstall_rechecks_each_family_and_leaves_custom_icons_and_user_choices() {
    let reg = Memory::default();
    save(&reg, EXE, &[".zip", ".rar"], Icons::all(), false).unwrap();
    let custom = string_value("custom artwork");
    let choice = string_value(Family::Zip.progid());
    reg.write(&icon(Family::Zip), "", Some(&custom)).unwrap();
    reg.write(CHOICE, "ProgId", Some(&choice)).unwrap();
    let plan = format_handlers::retire(EXE, |key, name| reg.read(key, name))
        .unwrap()
        .unwrap();
    let before = reg.0.borrow().clone();
    let owner = class(Family::Zip);
    reg.write(&owner, "QingZipExecutable", Some(&string_value(OTHER)))
        .unwrap();
    let zip = plan
        .iter()
        .find(|action| action.entry.name == Family::Zip.progid())
        .unwrap();
    assert!(!zip.current(&reg, EXE, false).unwrap());
    reg.write(&owner, "QingZipExecutable", Some(&string_value(EXE)))
        .unwrap();
    let mut undo = Vec::new();
    for action in plan {
        let entry = &action.entry;
        if reg.read(&entry.key, &entry.name).unwrap() == entry.value {
            assert!(action.current(&reg, EXE, false).unwrap());
            reg.write(&entry.key, &entry.name, None).unwrap();
            undo.push(action);
        }
    }
    assert_eq!(reg.read(&icon(Family::Zip), "").unwrap(), Some(custom));
    assert_eq!(reg.read(CHOICE, "ProgId").unwrap(), Some(choice));
    assert_eq!(reg.read(&icon(Family::Rar), "").unwrap(), None);
    for action in undo.into_iter().rev() {
        assert!(action.current(&reg, EXE, true).unwrap());
        let entry = action.entry;
        reg.write(&entry.key, &entry.name, entry.value.as_ref())
            .unwrap();
    }
    assert_eq!(*reg.0.borrow(), before);
}

#[test]
fn implicit_upgrade_never_drops_support_for_a_damaged_family() {
    let root = class(Family::Zip);
    for (key, name) in [
        (root.clone(), "QingZipExecutable"),
        (format!(r"{root}\shell\open\command"), ""),
        (
            r"Software\Classes\.zip\OpenWithProgids".to_string(),
            Family::Zip.progid(),
        ),
        (format!(r"{CAPABILITIES}\FileAssociations"), ".zip"),
        (r"Software\RegisteredApplications".to_string(), APP_NAME),
    ] {
        let reg = Memory::default();
        save(&reg, EXE, &[".zip", ".rar"], Icons::all(), false).unwrap();
        reg.write(&key, name, None).unwrap();
        let before = reg.0.borrow().clone();
        open_with::provision(&reg, EXE).unwrap();
        assert!(open_with::provision_native(&reg, EXE).is_err());
        assert_eq!(*reg.0.borrow(), before);
    }
}

#[test]
fn switching_away_from_a_masked_default_releases_its_orphan_on_the_next_save() {
    let reg = Memory::default();
    save(&reg, EXE, &[".zip", ".7z"], Icons::all(), false).unwrap();
    reg.write(CHOICE, "ProgId", Some(&string_value("Other.App")))
        .unwrap();
    let class_default = r"MachineClasses\.zip";
    reg.write(class_default, "", Some(&string_value(Family::Zip.progid())))
        .unwrap();
    save(&reg, EXE, &[".7z"], Icons::all(), false).unwrap();
    assert!(reg.read(&icon(Family::Zip), "").unwrap().is_some());
    let snapshot = settings::snapshot(&reg, EXE, Icons::all()).unwrap();
    reg.write(class_default, "", Some(&string_value("Changed")))
        .unwrap();
    assert!(settings::save_reviewed(
        &reg,
        EXE,
        snapshot.revision,
        vec![".7z".into()],
        vec![],
        false,
        Icons::all()
    )
    .unwrap_err()
    .contains("刷新"));
    save(&reg, EXE, &[], Icons::all(), false).unwrap();
    assert_eq!(reg.read(&icon(Family::Zip), "").unwrap(), None);
    assert_eq!(
        reg.read(&class(Family::Zip), "QingZipExecutable").unwrap(),
        None
    );
    assert_eq!(
        reg.read(CHOICE, "ProgId").unwrap(),
        Some(string_value("Other.App"))
    );
    assert_eq!(
        reg.read(class_default, "").unwrap(),
        Some(string_value("Changed"))
    );
}

#[test]
fn final_readback_rejects_late_icon_command_and_default_changes() {
    for (key, name) in [
        (icon(Family::Zip), ""),
        (
            format!(r"{}\shell\open\command", class(Family::Zip)),
            "DelegateExecute",
        ),
        (CHOICE.into(), "ProgId"),
    ] {
        let reg = Memory::default();
        let supported = format!(r"{APP}\SupportedTypes");
        let store = reg.intervene((&supported, ".zip"), (&key, name), "Changed");
        let revision = settings::snapshot(&store, EXE, Icons::all())
            .unwrap()
            .revision;
        assert!(settings::save_reviewed(
            &store,
            EXE,
            revision,
            vec![],
            vec![".zip".into()],
            false,
            Icons::all()
        )
        .is_err());
        assert_eq!(store.reg.0.borrow().len(), 1);
        assert_eq!(
            store.read(&key, name).unwrap(),
            Some(string_value("Changed"))
        );
    }
}

#[test]
fn uninstall_never_uses_a_replaced_dispatch_or_a_different_copy_as_its_anchor() {
    let reg = Memory::default();
    save(&reg, EXE, &[".zip"], Icons::all(), false).unwrap();
    let read = |key: &str, name: &str| reg.read(key, name);
    assert!(format_handlers::retire(OTHER, read).unwrap().is_none());
    let open = format!(r"Software\Classes\{PROGID}\shell\open");
    let command = format!(r"{open}\command");
    for (key, name) in [
        (OWNER_KEY, "ManagedBy"),
        (open.as_str(), "ExplorerCommandHandler"),
        (command.as_str(), "DelegateExecute"),
        (command.as_str(), ""),
    ] {
        let previous = reg.read(key, name).unwrap();
        reg.write(key, name, Some(&string_value("Changed")))
            .unwrap();
        assert!(!format_handlers::anchor(EXE, false, read).unwrap());
        assert!(format_handlers::retire(EXE, read).unwrap().is_none());
        reg.write(key, name, previous.as_ref()).unwrap();
    }
    reg.write(&command, "", None).unwrap();
    assert!(!format_handlers::anchor(EXE, false, read).unwrap());
    assert!(format_handlers::anchor(EXE, true, read).unwrap());
    reg.write(&command, "DelegateExecute", Some(&string_value("Changed")))
        .unwrap();
    assert!(!format_handlers::anchor(EXE, true, read).unwrap());
}
