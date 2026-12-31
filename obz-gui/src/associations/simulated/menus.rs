use super::*;
const QUICK: &str = r"Software\Classes\*\shell\qing-zip-quick-extract";
const SETTINGS: &str = r"Software\OpenArchive\Extraction";
const KEEP: &str = "KeepInitialArchive";
const FILES: &str = r"Software\Classes\*\shell\qing-zip-compress-files";
const SERVER: &str = r"Software\Classes\CLSID\{B1031E9C-F2AA-4658-8932-E2596415A942}";

fn file_fixture(reg: &Memory) {
    let quoted = format!(r#""{EXE}""#);
    for (key, name, value) in [
        (SERVER.to_owned(), "QingZipExecutable", EXE.to_owned()),
        (FILES.to_owned(), "QingZipExecutable", EXE.to_owned()),
        (FILES.to_owned(), "MultiSelectModel", "Player".to_owned()),
        (FILES.to_owned(), "MUIVerb", "用 qing-zip 压缩…".to_owned()),
        (FILES.to_owned(), "Icon", format!("{quoted},0")),
        (
            format!(r"{SERVER}\LocalServer32"),
            "",
            format!("{quoted} --shell-compress-server"),
        ),
        (
            format!(r"{FILES}\command"),
            "DelegateExecute",
            "{B1031E9C-F2AA-4658-8932-E2596415A942}".to_owned(),
        ),
    ] {
        reg.write(&key, name, Some(&string_value(&value))).unwrap();
    }
}

#[test]
fn quick_disposition_requires_an_exact_type_command_and_label() {
    let reg = Memory::default();
    let enabled = quick_menu::update(&reg, EXE, Some(true), None).unwrap();
    assert!(enabled.enabled && enabled.keep_initial);
    let recycle = quick_menu::update(&reg, EXE, None, Some(false)).unwrap();
    assert!(recycle.enabled && !recycle.keep_initial);
    for mut malformed in [string_value("0"), string_value("0\0unrecognized")] {
        if malformed == string_value("0") {
            malformed.kind = REG_BINARY;
        }
        reg.write(SETTINGS, KEEP, Some(&malformed)).unwrap();
        let status = quick_menu::status(&reg, EXE).unwrap();
        assert!(status.keep_initial && !status.enabled);
        let before = reg.0.borrow().clone();
        assert!(quick_menu::update(&reg, EXE, None, Some(false)).is_err());
        assert_eq!(*reg.0.borrow(), before);
    }
    reg.write(SETTINGS, KEEP, None).unwrap();
    let repaired = quick_menu::update(&reg, EXE, Some(true), None).unwrap();
    assert!(repaired.keep_initial && repaired.enabled);
    let command = format!(r"{QUICK}\command");
    assert_eq!(
        reg.read(&command, "").unwrap(),
        Some(string_value(&format!(
            r#""{EXE}" --quick-extract-keep "%1""#
        )))
    );
}

#[test]
fn quick_preference_does_not_reassign_a_different_copy() {
    let reg = Memory::default();
    quick_menu::update(&reg, EXE, Some(true), Some(false)).unwrap();
    let command = format!(r"{QUICK}\command");
    let old = reg.read(&command, "").unwrap();
    quick_menu::update(&reg, OTHER, None, Some(true)).unwrap();
    assert_eq!(reg.read(&command, "").unwrap(), old);
    let actual = quick_menu::status(&reg, EXE).unwrap();
    assert!(!actual.enabled && actual.keep_initial);
    quick_menu::update(&reg, OTHER, Some(false), None).unwrap();
    assert_eq!(reg.read(&command, "").unwrap(), old);
    let repaired = quick_menu::update(&reg, EXE, Some(true), None).unwrap();
    assert!(repaired.enabled && repaired.keep_initial);
    quick_menu::update(&reg, EXE, Some(false), None).unwrap();
    assert_eq!(reg.read(&command, "").unwrap(), None);
}

#[test]
fn quick_rejects_alternate_handler_and_never_rewrites_it() {
    for (key, name) in [
        (QUICK.to_owned(), "ExplorerCommandHandler"),
        (format!(r"{QUICK}\command"), "DelegateExecute"),
        (QUICK.to_owned(), "SubCommands"),
    ] {
        let reg = Memory::default();
        quick_menu::update(&reg, EXE, Some(true), Some(false)).unwrap();
        reg.write(&key, name, Some(&string_value("foreign")))
            .unwrap();
        assert!(!quick_menu::status(&reg, EXE).unwrap().enabled);
        let before = reg.0.borrow().clone();
        for enable in [true, false] {
            assert!(quick_menu::update(&reg, EXE, Some(enable), None).is_err());
            assert_eq!(*reg.0.borrow(), before);
        }
    }
}

#[test]
fn installer_restores_only_its_own_folder_changes_after_file_failure() {
    let reg = Memory::default();
    folder_menu::update(&reg, OTHER, true, false).unwrap();
    let previous = reg.0.borrow().clone();
    let first = folder_menu::install_both(&reg, EXE, || {
        assert!(folder_menu::matches(&reg, EXE)?);
        Err("file failed".into())
    });
    assert!(first.is_err());
    assert_eq!(*reg.0.borrow(), previous);
    let second = folder_menu::install_both(&reg, EXE, || {
        reg.write(FOLDER_MENU, "Icon", Some(&string_value("manual")))?;
        Err("file failed".into())
    });
    assert!(second.unwrap_err().contains("部分注册无法还原"));
    assert_eq!(
        reg.read(FOLDER_MENU, "Icon").unwrap(),
        Some(string_value("manual"))
    );
    assert_eq!(
        reg.read(FOLDER_MENU, "QingZipExecutable").unwrap(),
        Some(string_value(OTHER))
    );
}

#[test]
fn only_the_quoted_legacy_folder_command_can_be_upgraded() {
    let reg = Memory::default();
    let command = format!(r"{FOLDER_MENU}\command");
    let quoted = string_value(&format!(r#""{EXE}" --compress-folder "%1""#));
    let mut wrong = quoted.clone();
    wrong.kind = REG_EXPAND_SZ;
    reg.write(&command, "", Some(&wrong)).unwrap();
    reg.write(
        FOLDER_MENU,
        "MultiSelectModel",
        Some(&string_value("Single")),
    )
    .unwrap();
    let before = reg.0.borrow().clone();
    folder_menu::update(&reg, EXE, true, true).unwrap();
    assert_eq!(*reg.0.borrow(), before);
    reg.write(&command, "", Some(&quoted)).unwrap();
    folder_menu::update(&reg, EXE, true, true).unwrap();
    assert!(folder_menu::matches(&reg, EXE).unwrap());
    reg.write(FOLDER_MENU, "Unrelated", Some(&string_value("leave")))
        .unwrap();
    folder_menu::update(&reg, EXE, false, false).unwrap();
    assert_eq!(
        reg.read(FOLDER_MENU, "Unrelated").unwrap(),
        Some(string_value("leave"))
    );
    assert_eq!(reg.read(&command, "DelegateExecute").unwrap(), None);
}

#[test]
fn file_and_folder_selection_handlers_are_independent() {
    let reg = Memory::default();
    file_fixture(&reg);
    assert!(file_menu::enabled_for(&reg, EXE).unwrap());
    assert!(!folder_menu::matches(&reg, EXE).unwrap());
    folder_menu::update(&reg, EXE, true, false).unwrap();
    assert!(folder_menu::matches(&reg, EXE).unwrap());
    assert!(file_menu::enabled_for(&reg, EXE).unwrap());
    assert!(!file_menu::enabled_for(&reg, OTHER).unwrap());
    for (key, name) in [
        (format!(r"{FILES}\command"), ""),
        (format!(r"{SERVER}\TreatAs"), ""),
        (format!(r"{SERVER}\LocalServer32"), "ServerExecutable"),
    ] {
        reg.write(&key, name, Some(&string_value("other"))).unwrap();
        assert!(!file_menu::enabled_for(&reg, EXE).unwrap());
        assert!(folder_menu::matches(&reg, EXE).unwrap());
        reg.write(&key, name, None).unwrap();
    }
    reg.write(
        FOLDER_MENU,
        "ExplorerCommandHandler",
        Some(&string_value("other")),
    )
    .unwrap();
    assert!(!folder_menu::matches(&reg, EXE).unwrap());
    assert!(file_menu::enabled_for(&reg, EXE).unwrap());
    assert!(folder_menu::install_both(&reg, EXE, || panic!("unexpected file update")).is_err());
}

#[test]
fn candidate_handlers_with_other_delegates_cannot_be_claimed() {
    for root in [APP.to_owned(), format!(r"Software\Classes\{PROGID}")] {
        let reg = base();
        reg.write(
            &format!(r"{root}\shell\open\command"),
            "DelegateExecute",
            Some(&string_value("other")),
        )
        .unwrap();
        let before = reg.0.borrow().clone();
        assert!(select(&reg, EXE, &[".7z"]).is_err());
        assert_eq!(*reg.0.borrow(), before);
    }
}

#[test]
fn current_menu_view_identifies_a_change_of_portable_owner() {
    use settings::{previous_copy, Menu};
    let reg = Memory::default();
    assert_eq!(previous_copy(&reg, Menu::Quick, EXE).unwrap(), None);
    quick_menu::update(&reg, OTHER, Some(true), None).unwrap();
    assert_eq!(
        previous_copy(&reg, Menu::Quick, EXE).unwrap().as_deref(),
        Some(OTHER)
    );
    assert_eq!(
        previous_copy(&reg, Menu::KeepInitial, EXE)
            .unwrap()
            .as_deref(),
        Some(OTHER)
    );
    assert_eq!(previous_copy(&reg, Menu::File, EXE).unwrap(), None);
    assert_eq!(previous_copy(&reg, Menu::Folder, EXE).unwrap(), None);
    reg.write(
        QUICK,
        "QingZipExecutable",
        Some(&string_value(&format!("{OTHER}\0other"))),
    )
    .unwrap();
    assert!(previous_copy(&reg, Menu::Quick, EXE).is_err());
}

#[test]
fn folder_owner_survives_a_missing_verb_and_conflicting_roots_cannot_transfer() {
    let reg = Memory::default();
    let previous = || settings::previous_copy(&reg, settings::Menu::Folder, EXE);
    let class = folder_menu::CLASS;
    let owner = "QingZipExecutable";
    reg.write(class, owner, Some(&string_value(OTHER))).unwrap();
    assert_eq!(previous().unwrap().as_deref(), Some(OTHER));
    let before = reg.0.borrow().clone();
    for (enable, upgrade) in [(true, true), (false, false)] {
        folder_menu::update(&reg, EXE, enable, upgrade).unwrap();
        assert_eq!(*reg.0.borrow(), before);
    }
    reg.write(FOLDER_MENU, owner, Some(&string_value(EXE)))
        .unwrap();
    let conflict = reg.0.borrow().clone();
    assert!(previous().is_err());
    assert!(folder_menu::update(&reg, EXE, true, false).is_err());
    assert_eq!(*reg.0.borrow(), conflict);
    reg.write(FOLDER_MENU, owner, None).unwrap();
    folder_menu::update(&reg, EXE, true, false).unwrap();
    assert!(folder_menu::matches(&reg, EXE).unwrap());
    assert_eq!(previous().unwrap(), None);
    let mut wrong_type = string_value(EXE);
    wrong_type.kind = REG_EXPAND_SZ;
    for raw in [
        wrong_type,
        string_value(&format!("{EXE}\0other")),
        string_value("relative.exe"),
    ] {
        reg.write(class, owner, Some(&raw)).unwrap();
        let before = reg.0.borrow().clone();
        assert!(previous().is_err());
        assert!(folder_menu::update(&reg, EXE, true, false).is_err());
        assert_eq!(*reg.0.borrow(), before);
    }
}

#[test]
fn legacy_folder_command_cannot_claim_an_existing_unmarked_server() {
    let reg = Memory::default();
    folder_menu::update(&reg, EXE, true, false).unwrap();
    reg.write(folder_menu::CLASS, "QingZipExecutable", None)
        .unwrap();
    let before = reg.0.borrow().clone();
    for (enable, upgrade) in [(true, false), (true, true), (false, false)] {
        assert!(folder_menu::update(&reg, EXE, enable, upgrade).is_err());
        assert_eq!(*reg.0.borrow(), before);
    }
}

#[test]
fn late_quick_changes_do_not_silently_authorize_recycling() {
    let command = format!(r"{QUICK}\command");
    for (key, name, value) in [
        (SETTINGS, KEEP, "0"),
        (QUICK, "Icon", "user icon"),
        (QUICK, "ExplorerCommandHandler", "other"),
    ] {
        let reg = Memory::default();
        let race = reg.intervene((&command, ""), (key, name), value);
        assert!(quick_menu::update(&race, EXE, Some(true), None).is_err());
        assert!(!quick_menu::status(&reg, EXE).unwrap().enabled);
        assert_eq!(reg.0.borrow().len(), 1);
        assert_eq!(reg.read(key, name).unwrap(), Some(string_value(value)));
    }
    let reg = Memory::default();
    quick_menu::update(&reg, OTHER, Some(true), None).unwrap();
    let race = reg.intervene((SETTINGS, KEEP), (QUICK, "QingZipExecutable"), EXE);
    assert!(quick_menu::update(&race, EXE, None, Some(false)).is_err());
    assert_eq!(reg.read(SETTINGS, KEEP).unwrap(), None);
    assert!(quick_menu::status(&reg, EXE).unwrap().keep_initial);
}

#[test]
fn paired_folder_enable_checks_dispatch_again_before_touching_the_file_verb() {
    let reg = Memory::default();
    let server = format!(r"{}\LocalServer32", folder_menu::CLASS);
    let race = reg.intervene(
        (FOLDER_MENU, "MultiSelectModel"),
        (&server, "ServerExecutable"),
        "other",
    );
    assert!(folder_menu::install_both(&race, EXE, || panic!("file edit must not start")).is_err());
    assert_eq!(reg.0.borrow().len(), 1);
    assert_eq!(
        reg.read(&server, "ServerExecutable").unwrap(),
        Some(string_value("other"))
    );
}
