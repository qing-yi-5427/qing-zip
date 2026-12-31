//! Exercise the production file menu plan and ordinary value rollback using
//! only the in-memory store. Never open a registry key or start a transaction.
use super::*;
use file_menu::{
    plan::{prepare, Plan},
    CLASS, VERB,
};

const OWNER: &str = "QingZipExecutable";

fn open(reg: &Memory, path: &str) -> Result<Option<String>, String> {
    let key = path.to_lowercase();
    let prefix = format!("{key}\\");
    let exists = reg
        .0
        .borrow()
        .keys()
        .any(|(name, _)| name == &key || name.starts_with(&prefix));
    Ok(exists.then_some(key))
}

pub(super) fn plan(reg: &Memory, exe: &str, enable: bool) -> Result<Option<Plan>, String> {
    prepare(
        exe,
        enable,
        true,
        |path| open(reg, path),
        |key, name| reg.read(key, name),
    )
}

fn update(reg: &Memory, exe: &str, enable: bool, fail: Option<usize>) -> Result<(), String> {
    if let Some(plan) = plan(reg, exe, enable)? {
        file_menu::plan::apply_fallback(reg, exe, enable, plan.edits, fail)?;
    }
    Ok(())
}

#[test]
fn file_plan_orders_publication_and_child_cleanup() {
    let reg = Memory::default();
    let first = plan(&reg, EXE, true).unwrap().unwrap();
    let server = format!(r"{CLASS}\LocalServer32");
    let command = format!(r"{VERB}\command");
    assert_eq!(
        first.cleanup,
        [server.as_str(), CLASS, command.as_str(), VERB]
    );
    let changes = first.edits;
    assert_eq!(changes.len(), 7);
    assert_eq!(changes[0].key, CLASS);
    assert_eq!(changes[6].name, "DelegateExecute");
    assert!(changes.iter().all(|edit| edit.expected == Some(None)));
    let guarded = prepare(EXE, true, false, |p| open(&reg, p), |k, n| reg.read(k, n))
        .unwrap()
        .unwrap();
    assert!(guarded.cleanup.is_empty());
    apply_edits(&reg, changes, None).unwrap();
    assert!(file_menu::enabled_for(&reg, EXE).unwrap());
    assert!(plan(&reg, EXE, true).unwrap().unwrap().edits.is_empty());
    assert_eq!(
        string_data(reg.read(&server, "").unwrap()),
        Some(format!(r#""{EXE}" --shell-compress-server"#))
    );
    reg.write(VERB, "Unrelated", Some(&string_value("stay")))
        .unwrap();
    let remove = plan(&reg, EXE, false).unwrap().unwrap();
    assert_eq!(remove.cleanup, first.cleanup);
    assert_eq!(remove.edits[0].name, "DelegateExecute");
    assert!(remove.edits.iter().all(|edit| edit.value.is_none()));
    apply_edits(&reg, remove.edits, None).unwrap();
    assert_eq!(reg.0.borrow().len(), 1);
    assert_eq!(
        reg.read(VERB, "Unrelated").unwrap(),
        Some(string_value("stay"))
    );
}

#[test]
fn rollback_restores_every_file_edit_and_paired_folder_change() {
    let reg = Memory::default();
    for (exe, enable, count) in [(EXE, true, 7), (OTHER, true, 4), (OTHER, false, 7)] {
        let before = reg.0.borrow().clone();
        let changes = plan(&reg, exe, enable).unwrap().unwrap();
        assert_eq!(changes.edits.len(), count);
        for fail in 0..count {
            assert!(update(&reg, exe, enable, Some(fail)).is_err());
            assert_eq!(*reg.0.borrow(), before, "interruption {fail}/{count}");
        }
        update(&reg, exe, enable, None).unwrap();
        assert_eq!(file_menu::enabled_for(&reg, exe).unwrap(), enable);
    }
    assert!(reg.0.borrow().is_empty());
    folder_menu::install_both(&reg, OTHER, || update(&reg, OTHER, true, None)).unwrap();
    let before = reg.0.borrow().clone();
    for i in 0..4 {
        assert!(folder_menu::install_both(&reg, EXE, || update(&reg, EXE, true, Some(i))).is_err());
        assert_eq!(*reg.0.borrow(), before);
    }
    assert!(folder_menu::matches(&reg, OTHER).unwrap());
    assert!(file_menu::enabled_for(&reg, OTHER).unwrap());
}

#[test]
fn legacy_single_upgrade_requires_the_same_file_owner() {
    let reg = Memory::default();
    update(&reg, EXE, true, None).unwrap();
    reg.write(VERB, "MultiSelectModel", Some(&string_value("Single")))
        .unwrap();
    assert!(!file_menu::enabled_for(&reg, EXE).unwrap());
    assert!(plan(&reg, OTHER, true).is_err());
    assert!(plan(&reg, OTHER, false).unwrap().is_none());
    let repair = plan(&reg, EXE, true).unwrap().unwrap();
    assert_eq!(repair.edits.len(), 1);
    apply_edits(&reg, repair.edits, None).unwrap();
    assert_eq!(
        reg.read(VERB, "MultiSelectModel").unwrap(),
        Some(string_value("Player"))
    );
    assert!(file_menu::enabled_for(&reg, EXE).unwrap());
}

#[test]
fn partial_owner_is_visible_and_conflicting_roots_cannot_be_claimed() {
    use settings::{previous_copy, Menu};
    let reg = Memory::default();
    let previous = || previous_copy(&reg, Menu::File, EXE);
    assert_eq!(previous().unwrap(), None);
    reg.write(CLASS, OWNER, Some(&string_value(OTHER))).unwrap();
    assert_eq!(previous().unwrap().as_deref(), Some(OTHER));
    assert!(plan(&reg, EXE, false).unwrap().is_none());
    let repair = plan(&reg, EXE, true).unwrap().unwrap();
    assert!(!repair.cleanup.iter().any(|key| key == CLASS));
    reg.write(VERB, OWNER, Some(&string_value(EXE))).unwrap();
    assert!(previous().is_err());
    assert!(plan(&reg, EXE, true).is_err());
    reg.write(VERB, OWNER, None).unwrap();
    let mut wrong_kind = string_value(OTHER);
    wrong_kind.kind = REG_EXPAND_SZ;
    for invalid in [
        wrong_kind,
        string_value(&format!("{OTHER}\0hidden")),
        string_value("relative.exe"),
    ] {
        reg.write(CLASS, OWNER, Some(&invalid)).unwrap();
        assert!(previous().is_err());
        assert!(plan(&reg, EXE, true).is_err());
    }
    // An empty key is not equivalent to a new registration.
    assert!(prepare::<String>(EXE, true, true, |p| Ok(Some(p.into())), |_, _| Ok(None)).is_err());
}

#[test]
fn stale_file_plan_cannot_overwrite_an_intervening_change() {
    let reg = Memory::default();
    update(&reg, EXE, true, None).unwrap();
    let switch = plan(&reg, OTHER, true).unwrap().unwrap();
    reg.write(VERB, "Icon", Some(&string_value("manual")))
        .unwrap();
    let changed = reg.0.borrow().clone();
    assert!(apply_edits(&reg, switch.edits, None).is_err());
    assert_eq!(*reg.0.borrow(), changed);
    assert!(plan(&reg, OTHER, true).is_err());
    update(&reg, EXE, false, None).unwrap();
    assert_eq!(
        reg.read(VERB, "Icon").unwrap(),
        Some(string_value("manual"))
    );
    assert_eq!(reg.0.borrow().len(), 1);
}

#[test]
fn alternate_dispatch_or_replaced_delegate_is_preserved() {
    let reg = Memory::default();
    update(&reg, EXE, true, None).unwrap();
    let command = format!(r"{VERB}\command");
    for (key, name) in [
        (VERB.to_owned(), "ExplorerCommandHandler"),
        (command.clone(), ""),
        (format!(r"{CLASS}\LocalServer32"), "ServerExecutable"),
        (format!(r"{CLASS}\InprocServer32"), ""),
    ] {
        reg.write(&key, name, Some(&string_value("foreign")))
            .unwrap();
        let before = reg.0.borrow().clone();
        for enable in [true, false] {
            assert!(update(&reg, EXE, enable, None).is_err());
            assert_eq!(*reg.0.borrow(), before);
        }
        reg.write(&key, name, None).unwrap();
    }
    reg.write(&command, "DelegateExecute", Some(&string_value("foreign")))
        .unwrap();
    assert!(plan(&reg, EXE, true).is_err());
    assert!(plan(&reg, EXE, false).unwrap().is_none());
}

#[test]
fn late_file_takeover_restores_the_paired_folder_and_all_unchanged_file_values() {
    let reg = Memory::default();
    folder_menu::install_both(&reg, OTHER, || update(&reg, OTHER, true, None)).unwrap();
    let expected = reg.0.borrow().clone();
    let late = reg.intervene((VERB, OWNER), (VERB, "MUIVerb"), "custom");
    let result = folder_menu::install_both(&late, EXE, || {
        let edits = plan(&reg, EXE, true)?.unwrap().edits;
        file_menu::plan::apply_fallback(&late, EXE, true, edits, None)
    });
    assert!(result.is_err());
    assert!(folder_menu::matches(&reg, OTHER).unwrap());
    assert_eq!(
        reg.read(VERB, "MUIVerb").unwrap(),
        Some(string_value("custom"))
    );
    reg.write(VERB, "MUIVerb", Some(&string_value("用 qing-zip 压缩…")))
        .unwrap();
    assert_eq!(*reg.0.borrow(), expected);
}
