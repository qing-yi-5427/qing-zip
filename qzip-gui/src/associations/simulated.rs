//! These tests have no handles, Win32 calls, or fallback to the user's hive.
mod files;
mod icons;
mod menus;
mod setup;
use super::*;
use std::{cell::RefCell, collections::BTreeMap};

#[derive(Default)]
pub(super) struct Memory(RefCell<BTreeMap<(String, String), RawValue>>);
impl RegistryStore for Memory {
    fn read(&self, key: &str, name: &str) -> Result<Option<RawValue>, String> {
        Ok(self
            .0
            .borrow()
            .get(&(key.to_lowercase(), name.to_lowercase()))
            .cloned())
    }
    fn write(&self, key: &str, name: &str, value: Option<&RawValue>) -> Result<(), String> {
        let address = (key.to_lowercase(), name.to_lowercase());
        let mut values = self.0.borrow_mut();
        if let Some(value) = value {
            values.insert(address, value.clone());
        } else {
            values.remove(&address);
        }
        Ok(())
    }
    fn classes_default(&self, ext: &str) -> Result<Option<String>, String> {
        Ok(string_data(
            self.read(&format!(r"MachineClasses\{ext}"), "")?,
        ))
    }
    fn remove_empty(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

/// Simulate one external change during a write. The injected value never
/// participates in our rollback and no operating-system store is involved.
pub(super) struct Interleaved<'a> {
    reg: &'a Memory,
    trigger: (&'a str, &'a str),
    destination: (&'a str, &'a str),
    value: RawValue,
    fired: std::cell::Cell<bool>,
}
impl Memory {
    pub(super) fn intervene<'a>(
        &'a self,
        trigger: (&'a str, &'a str),
        destination: (&'a str, &'a str),
        value: &str,
    ) -> Interleaved<'a> {
        Interleaved {
            reg: self,
            trigger,
            destination,
            value: string_value(value),
            fired: std::cell::Cell::new(false),
        }
    }
}
impl RegistryStore for Interleaved<'_> {
    fn read(&self, key: &str, name: &str) -> Result<Option<RawValue>, String> {
        self.reg.read(key, name)
    }
    fn write(&self, key: &str, name: &str, value: Option<&RawValue>) -> Result<(), String> {
        self.reg.write(key, name, value)?;
        if self.trigger == (key, name) && !self.fired.replace(true) {
            self.reg
                .write(self.destination.0, self.destination.1, Some(&self.value))?;
        }
        Ok(())
    }
    fn classes_default(&self, ext: &str) -> Result<Option<String>, String> {
        self.reg.classes_default(ext)
    }
    fn remove_empty(&self, path: &str) -> Result<(), String> {
        self.reg.remove_empty(path)
    }
}

const EXE: &str = r"C:\应用 程序\qing-zip.exe";
const OTHER: &str = r"D:\Portable\qing-zip.exe";
const CHOICE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.zip\UserChoice";
const APP: &str = r"Software\Classes\Applications\qing-zip.exe";

fn select(reg: &Memory, exe: &str, formats: &[&str]) -> Result<(), String> {
    let selected = formats.iter().map(|s| s.to_string()).collect();
    let mut edits = registration_edits(reg, &selected, exe)?;
    edits.push(open_with::choice_marker(reg, &selected)?);
    apply_edits(reg, edits, None)
}
fn base() -> Memory {
    let reg = Memory::default();
    select(&reg, EXE, &[".zip", ".rar"]).unwrap();
    reg
}
#[test]
fn default_choice_other_candidates_and_handlers_survive() {
    let reg = Memory::default();
    let zip = r"Software\Classes\.zip";
    let others = [
        (CHOICE, "ProgId", PROGID),
        (CHOICE, "Hash", "Windows"),
        (zip, "", "Other"),
        (r"Software\Classes\.zip\OpenWithProgids", "Other", "Other"),
    ];
    for (key, name, value) in others {
        reg.write(key, name, Some(&string_value(value))).unwrap();
    }
    select(&reg, EXE, &[".zip", ".7z"]).unwrap();
    let zip = reg
        .statuses()
        .unwrap()
        .into_iter()
        .find(|s| s.extension == ".zip")
        .unwrap();
    assert!(zip.registered && zip.is_default);
    select(&reg, EXE, &[]).unwrap();
    assert_eq!(registration::handler(&reg).unwrap().as_deref(), Some(EXE));
    assert_eq!(open_with::owner(&reg).unwrap().as_deref(), Some(EXE));
    assert!(!reg.advertised().unwrap());
    assert!(reg.statuses().unwrap().iter().all(|s| !s.registered));
    for (key, name, value) in others {
        assert_eq!(reg.read(key, name).unwrap(), Some(string_value(value)));
    }
}
#[test]
fn every_managed_value_must_match_before_it_can_change() {
    let progid = format!(r"Software\Classes\{PROGID}");
    let entries = owned_values(&progid, EXE, &open_command(EXE).unwrap())
        .into_iter()
        .chain(open_with::watch(EXE).unwrap());
    let reg = base();
    let mut checked = 0;
    for entry in entries {
        let old = reg.read(&entry.key, &entry.name).unwrap();
        if old.is_none() && entry.name != "OpenWithDisabled" {
            continue;
        }
        let mut other = old.clone().unwrap_or_else(|| string_value("1"));
        other.kind = REG_BINARY;
        reg.write(&entry.key, &entry.name, Some(&other)).unwrap();
        let before = reg.0.borrow().clone();
        assert!(
            select(&reg, EXE, &[".zip", ".rar", ".7z"]).is_err(),
            "{} {}",
            entry.key,
            entry.name
        );
        assert_eq!(*reg.0.borrow(), before);
        reg.write(&entry.key, &entry.name, old.as_ref()).unwrap();
        checked += 1;
    }
    assert_eq!(checked, 19);
}
#[test]
fn new_command_or_malformed_capability_cannot_be_repaired_over() {
    for (key, name, value) in [
        (
            format!(r"Software\Classes\{PROGID}\shell\open\command"),
            "",
            open_command(r"D:\other.exe").unwrap(),
        ),
        (
            format!(r"{CAPABILITIES}\FileAssociations"),
            ".zip",
            format!("{PROGID}\0other"),
        ),
        (format!(r"{APP}\shell\open\command"), "", "other".to_owned()),
        (
            CAPABILITIES.to_owned(),
            "ApplicationDescription",
            "modified".to_owned(),
        ),
    ] {
        let reg = base();
        reg.write(&key, name, Some(&string_value(&value))).unwrap();
        let before = reg.0.borrow().clone();
        assert!(select(&reg, EXE, &[".zip"]).is_err());
        assert!(select(&reg, EXE, &[]).is_err());
        assert_eq!(*reg.0.borrow(), before);
    }
}
#[test]
fn draft_expires_on_takeover_even_with_the_same_selected_formats() {
    let reg = base();
    let before = settings::snapshot(&reg, EXE, Default::default()).unwrap();
    select(&reg, OTHER, &[".zip", ".rar"]).unwrap();
    let after = settings::snapshot(&reg, EXE, Default::default()).unwrap();
    assert_eq!(after.previous_copy.as_deref(), Some(OTHER));
    let expected = reg.0.borrow().clone();
    let original = vec![".zip".to_owned(), ".rar".to_owned()];
    assert!(settings::save_reviewed(
        &reg,
        EXE,
        before.revision,
        original.clone(),
        vec![".zip".into()],
        false,
        Default::default()
    )
    .is_err());
    assert!(settings::save_reviewed(
        &reg,
        EXE,
        after.revision.clone(),
        original.clone(),
        vec![],
        false,
        Default::default()
    )
    .is_err());
    assert_eq!(*reg.0.borrow(), expected);
    settings::save_reviewed(
        &reg,
        EXE,
        after.revision,
        original.clone(),
        original,
        true,
        Default::default(),
    )
    .unwrap();
    assert_eq!(registration::handler(&reg).unwrap().as_deref(), Some(EXE));
    assert_eq!(open_with::owner(&reg).unwrap().as_deref(), Some(EXE));
}
#[test]
fn draft_expires_on_userchoice_or_same_selection_metadata_change() {
    for (key, name, value) in [
        (CHOICE.to_string(), "ProgId", "Other.app"),
        (format!(r"{APP}\SupportedTypes"), ".rar", "nonempty"),
        (CAPABILITIES.to_string(), "ApplicationName", "other"),
    ] {
        let reg = base();
        let snapshot = settings::snapshot(&reg, EXE, Default::default()).unwrap();
        reg.write(&key, name, Some(&string_value(value))).unwrap();
        let before = reg.0.borrow().clone();
        let reason = settings::save_reviewed(
            &reg,
            EXE,
            snapshot.revision,
            vec![".zip".into(), ".rar".into()],
            vec![".zip".into()],
            false,
            Default::default(),
        )
        .unwrap_err();
        assert!(reason.contains("刷新"));
        assert_eq!(*reg.0.borrow(), before);
    }
}
#[test]
fn stale_field_during_apply_rolls_back_only_our_own_edits() {
    let reg = base();
    let selected = selections(vec![".7z".to_owned()]).unwrap();
    let plan = registration_edits(&reg, &selected, EXE).unwrap();
    reg.write(
        CAPABILITIES,
        "ApplicationName",
        Some(&string_value("changed")),
    )
    .unwrap();
    let expected = reg.0.borrow().clone();
    assert!(apply_edits(&reg, plan, None).is_err());
    assert_eq!(*reg.0.borrow(), expected);
}
#[test]
fn interrupted_save_restores_previously_reviewed_values_at_each_step() {
    let reg = base();
    let before = reg.0.borrow().clone();
    let selected = selections(vec![".7z".to_owned()]).unwrap();
    let plan = registration_edits(&reg, &selected, OTHER).unwrap();
    for index in 0..plan.len() {
        assert!(apply_edits(&reg, plan.clone(), Some(index)).is_err());
        assert_eq!(*reg.0.borrow(), before, "edit {index}");
    }
}
