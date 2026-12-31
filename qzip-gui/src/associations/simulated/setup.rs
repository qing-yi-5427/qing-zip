//! Installer actions against synthetic registration data only. The callback
//! uses the production file plan with a memory store, never a registry handle.
use super::*;
use crate::associations::setup::{local_only, provision, Choice};

const OWNER: &str = "QingZipExecutable";
const KEEP: &str = "KeepInitialArchive";
const SETTINGS: &str = r"Software\OpenArchive\Extraction";

fn compression(reg: &Memory, exe: &str) -> Result<(), String> {
    provision(reg, exe, Choice::Compression, || {
        let edits = files::plan(reg, exe, true)?.unwrap().edits;
        local_only(&edits, exe)?;
        file_menu::plan::apply_fallback(reg, exe, true, edits, None)
    })
}

fn quick(reg: &Memory, exe: &str) -> Result<(), String> {
    provision(reg, exe, Choice::Quick, || panic!("wrong action"))
}

fn offered(reg: &dyn RegistryStore, exe: &str) -> Result<(), String> {
    provision(reg, exe, Choice::OpenWith, || panic!("wrong setup action"))
}

fn upgrade(reg: &dyn RegistryStore, exe: &str) -> Result<(), String> {
    provision(reg, exe, Choice::UpgradeQuick, || {
        panic!("wrong setup action")
    })
}

// 0.18.0 optional setup selected --quick-extract but did not persist
// KeepInitialArchive when the user had never chosen either disposition.
fn legacy_default() -> Memory {
    let reg = Memory::default();
    quick_menu::update(&reg, EXE, Some(true), Some(false)).unwrap();
    reg.write(SETTINGS, KEEP, None).unwrap();
    assert_eq!(reg.0.borrow().len(), 7);
    assert_eq!(
        reg.read(quick_menu::VERB, "MUIVerb").unwrap(),
        Some(string_value("用 qing-zip 一键解压（成功后回收原包）"))
    );
    assert_eq!(
        reg.read(&format!(r"{}\command", quick_menu::VERB), "")
            .unwrap(),
        Some(string_value(&format!(r#""{EXE}" --quick-extract "%1""#)))
    );
    reg
}

#[test]
fn legacy_upgrade_only_aligns_the_unset_quick_command_and_caption() {
    let reg = legacy_default();
    let old = quick_menu::status(&reg, EXE).unwrap();
    assert!(old.keep_initial && !old.enabled);
    let expected = legacy_default();
    expected
        .write(
            quick_menu::VERB,
            "MUIVerb",
            Some(&string_value("用 qing-zip 一键解压（保留原包）")),
        )
        .unwrap();
    expected
        .write(
            &format!(r"{}\command", quick_menu::VERB),
            "",
            Some(&string_value(&format!(
                r#""{EXE}" --quick-extract-keep "%1""#
            ))),
        )
        .unwrap();
    for _ in 0..2 {
        upgrade(&reg, EXE).unwrap();
        assert_eq!(*reg.0.borrow(), *expected.0.borrow());
        assert_eq!(reg.read(SETTINGS, KEEP).unwrap(), None);
        let current = quick_menu::status(&reg, EXE).unwrap();
        assert!(current.enabled && current.keep_initial);
    }
}

#[test]
fn legacy_upgrade_never_enables_or_adopts_a_quick_verb_or_changes_preferences() {
    let disabled = Memory::default();
    upgrade(&disabled, EXE).unwrap();
    assert!(disabled.0.borrow().is_empty());
    let reg = legacy_default();
    let before = reg.0.borrow().clone();
    upgrade(&reg, OTHER).unwrap();
    assert_eq!(*reg.0.borrow(), before);
    for keep in [false, true] {
        let reg = Memory::default();
        quick_menu::update(&reg, EXE, Some(true), Some(keep)).unwrap();
        let before = reg.0.borrow().clone();
        upgrade(&reg, EXE).unwrap();
        assert_eq!(*reg.0.borrow(), before);
        // Another portable copy can change the shared disposition without
        // moving the verb. Never repair a mismatched command on its behalf.
        quick_menu::update(&reg, OTHER, None, Some(!keep)).unwrap();
        assert!(!quick_menu::status(&reg, EXE).unwrap().enabled);
        let before = reg.0.borrow().clone();
        upgrade(&reg, OTHER).unwrap();
        assert!(upgrade(&reg, EXE).is_err());
        assert_eq!(*reg.0.borrow(), before);
    }
    reg.write(SETTINGS, KEEP, Some(&string_value("invalid")))
        .unwrap();
    let before = reg.0.borrow().clone();
    assert!(upgrade(&reg, EXE).is_err());
    assert_eq!(*reg.0.borrow(), before);
    let mut binary = string_value("0");
    binary.kind = REG_BINARY;
    reg.write(SETTINGS, KEEP, Some(&binary)).unwrap();
    let before = reg.0.borrow().clone();
    assert!(upgrade(&reg, EXE).is_err());
    assert_eq!(*reg.0.borrow(), before);
}

#[test]
fn legacy_upgrade_rejects_missing_or_edited_quick_fields_and_delegates() {
    let command = format!(r"{}\command", quick_menu::VERB);
    for (key, name) in [
        (quick_menu::VERB, "MUIVerb"),
        (quick_menu::VERB, "Icon"),
        (quick_menu::VERB, "AppliesTo"),
        (quick_menu::VERB, "NeverDefault"),
        (quick_menu::VERB, "MultiSelectModel"),
        (&command, ""),
        (&command, "DelegateExecute"),
        (quick_menu::VERB, "ExplorerCommandHandler"),
    ] {
        for keep in [None, Some(false), Some(true)] {
            let reg = legacy_default();
            if keep.is_some() {
                quick_menu::update(&reg, EXE, Some(true), keep).unwrap();
            }
            let original = reg.read(key, name).unwrap();
            for value in [None, Some(string_value("other"))] {
                if original == value {
                    continue;
                }
                reg.write(key, name, value.as_ref()).unwrap();
                let before = reg.0.borrow().clone();
                assert!(upgrade(&reg, EXE).is_err(), "{keep:?} {key} {name}");
                assert_eq!(*reg.0.borrow(), before);
            }
        }
    }
}

#[test]
fn legacy_upgrade_rolls_back_its_own_changes_and_preserves_late_edits() {
    let command = format!(r"{}\command", quick_menu::VERB);
    let label = (quick_menu::VERB, "MUIVerb");
    for (trigger, destination, value) in [
        (label, (SETTINGS, KEEP), "0"),
        (label, (quick_menu::VERB, OWNER), OTHER),
        (label, (&command, ""), "new command"),
        ((command.as_str(), ""), label, "user caption"),
        (
            (command.as_str(), ""),
            (&command, "DelegateExecute"),
            "other handler",
        ),
    ] {
        let reg = legacy_default();
        let expected = legacy_default();
        expected
            .write(destination.0, destination.1, Some(&string_value(value)))
            .unwrap();
        let late = reg.intervene(trigger, destination, value);
        assert!(upgrade(&late, EXE).is_err());
        assert_eq!(*reg.0.borrow(), *expected.0.borrow());
    }
}

#[test]
fn native_setup_reports_foreign_open_with_but_honors_explicit_opt_out() {
    let reg = Memory::default();
    offered(&reg, EXE).unwrap();
    let before = reg.0.borrow().clone();
    offered(&reg, EXE).unwrap();
    assert!(offered(&reg, OTHER).is_err());
    assert_eq!(*reg.0.borrow(), before);
    select(&reg, EXE, &[]).unwrap();
    let disabled = reg.0.borrow().clone();
    offered(&reg, EXE).unwrap();
    assert_eq!(*reg.0.borrow(), disabled);
    reg.write(
        OWNER_KEY,
        "OpenWithDisabled",
        Some(&string_value("unknown")),
    )
    .unwrap();
    let malformed = reg.0.borrow().clone();
    assert!(offered(&reg, EXE).is_err());
    assert_eq!(*reg.0.borrow(), malformed);
}

#[test]
fn native_setup_only_adds_missing_application_fields_and_honors_late_opt_out() {
    let reg = base();
    let before = reg.0.borrow().clone();
    reg.write(APP, "FriendlyAppName", None).unwrap();
    offered(&reg, EXE).unwrap();
    assert_eq!(*reg.0.borrow(), before);
    reg.write(APP, "FriendlyAppName", None).unwrap();
    let late = reg.intervene(
        (APP, "FriendlyAppName"),
        (OWNER_KEY, "OpenWithDisabled"),
        "1",
    );
    assert!(offered(&late, EXE).is_err());
    assert_eq!(reg.read(APP, "FriendlyAppName").unwrap(), None);
    assert_eq!(
        reg.read(OWNER_KEY, "OpenWithDisabled").unwrap(),
        Some(string_value("1"))
    );
}

#[test]
fn native_setup_never_takes_a_partial_or_complete_portable_menu() {
    for root in [
        file_menu::CLASS,
        file_menu::VERB,
        folder_menu::CLASS,
        FOLDER_MENU,
    ] {
        let reg = Memory::default();
        reg.write(root, OWNER, Some(&string_value(OTHER))).unwrap();
        let before = reg.0.borrow().clone();
        assert!(compression(&reg, EXE).is_err(), "{root}");
        assert_eq!(*reg.0.borrow(), before);
    }
    let reg = Memory::default();
    compression(&reg, OTHER).unwrap();
    let before = reg.0.borrow().clone();
    compression(&reg, OTHER).unwrap();
    assert!(file_menu::enabled_for(&reg, OTHER).unwrap());
    assert!(folder_menu::matches(&reg, OTHER).unwrap());
    assert!(compression(&reg, EXE).is_err());
    // A transfer must also fail at the actual write plan if the initial
    // inspection happened before the other copy appeared.
    let edits = files::plan(&reg, EXE, true).unwrap().unwrap().edits;
    assert!(local_only(&edits, EXE).is_err());
    assert!(folder_menu::install_local(&reg, EXE, || panic!("file edit")).is_err());
    assert_eq!(*reg.0.borrow(), before);
}

#[test]
fn native_setup_reports_skipped_file_enable_and_restores_the_folder() {
    let reg = Memory::default();
    assert!(provision(&reg, EXE, Choice::Compression, || Ok(())).is_err());
    assert!(reg.0.borrow().is_empty());
    let server = format!(r"{}\LocalServer32", file_menu::CLASS);
    let late = reg.intervene(
        (FOLDER_MENU, "MultiSelectModel"),
        (file_menu::CLASS, OWNER),
        OTHER,
    );
    assert!(provision(&late, EXE, Choice::Compression, || panic!("file edit")).is_err());
    assert_eq!(reg.0.borrow().len(), 1);
    assert_eq!(reg.read(&server, "").unwrap(), None);
    assert_eq!(
        reg.read(file_menu::CLASS, OWNER).unwrap(),
        Some(string_value(OTHER))
    );
}

#[test]
fn native_setup_preserves_existing_quick_choices_and_cannot_enable_recycling() {
    let reg = Memory::default();
    reg.write(SETTINGS, KEEP, Some(&string_value("0"))).unwrap();
    let before = reg.0.borrow().clone();
    assert!(quick(&reg, EXE).is_err());
    assert!(quick_menu::install_keep(&reg, EXE).is_err());
    assert_eq!(*reg.0.borrow(), before);
    reg.write(SETTINGS, KEEP, None).unwrap();
    quick(&reg, EXE).unwrap();
    let status = quick_menu::status(&reg, EXE).unwrap();
    assert!(status.enabled && status.keep_initial);
    let before = reg.0.borrow().clone();
    assert!(quick(&reg, OTHER).is_err());
    assert!(quick_menu::install_keep(&reg, OTHER).is_err());
    assert_eq!(*reg.0.borrow(), before);
    quick_menu::update(&reg, EXE, None, Some(false)).unwrap();
    let before = reg.0.borrow().clone();
    quick(&reg, EXE).unwrap();
    assert!(quick(&reg, OTHER).is_err());
    assert_eq!(*reg.0.borrow(), before);
    let status = quick_menu::status(&reg, EXE).unwrap();
    assert!(status.enabled && !status.keep_initial);
}
