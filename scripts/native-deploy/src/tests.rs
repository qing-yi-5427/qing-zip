//! No installer entry points or real registration. File exercises use fresh
//! temporary folders. Tests using retained release bytes require an opt-in.
use super::*;
use catalog::{GUI, REMOVE, encode, legacy, may_load, parse, plan};
use registration::{entries, owner};
use update::{Action, switch};

#[path = "icon_tests.rs"]
mod icons;
#[path = "rollback_tests.rs"]
mod rollback;
#[path = "simulation.rs"]
mod simulation;

const VERSION: &str = "0.19.0-dev.1";
const ROOT: &str = r"C:\Example\青 压缩";

// e3aa609c:scripts/installer.nsi, x64 HKCU writes. Construct the two
// legacy records independently of the new installer's serializer.
fn legacy_entries(root: &str) -> registration::Entries {
    use winreg::{
        RegValue,
        enums::{REG_DWORD, REG_SZ},
    };
    const PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\qing-zip";
    let text = |s: &str| RegValue {
        bytes: s
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
            .into(),
        vtype: REG_SZ,
    };
    let flag = || RegValue {
        bytes: 1u32.to_le_bytes().to_vec().into(),
        vtype: REG_DWORD,
    };
    let uninstall = format!(r#""{root}\Uninstall.exe""#);
    BTreeMap::from([
        ((r"Software\qing-zip\Installer", "InstallDir"), text(root)),
        ((PATH, "DisplayName"), text("qing-zip")),
        ((PATH, "DisplayVersion"), text("0.18.0")),
        (
            (PATH, "DisplayIcon"),
            text(&format!(r"{root}\qing-zip.exe,0")),
        ),
        ((PATH, "InstallLocation"), text(root)),
        ((PATH, "UninstallString"), text(&uninstall)),
        (
            (PATH, "QuietUninstallString"),
            text(&format!("{uninstall} /S")),
        ),
        (
            (PATH, "URLInfoAbout"),
            text("https://github.com/qing-yi-5427/qing-zip"),
        ),
        ((PATH, "NoModify"), flag()),
        ((PATH, "NoRepair"), flag()),
    ])
}

fn sample() -> Files {
    let mut current = legacy().unwrap();
    current.retain(|name, _| {
        !name.starts_with("assets/screenshots/") && name != "qing_zip_app.dll" && name != REMOVE
    });
    current.insert(GUI.into(), "a".repeat(64));
    for (old, new) in [
        ("obz.exe", "qzip.exe"),
        ("obz-worker.exe", "qzip-worker.exe"),
        ("runtime/zpaq/obz-zpaq.exe", "runtime/zpaq/qzip-zpaq.exe"),
    ] {
        let hash = current.remove(old).unwrap();
        current.insert(new.into(), hash);
    }
    current.insert("licenses/NSIS-COPYING.txt".into(), "b".repeat(64));
    current
}
fn receipt() -> Files {
    let mut files = sample();
    files.insert(REMOVE.into(), "c".repeat(64));
    files
}

#[test]
fn legacy_catalog_matches_pinned_release_shape() {
    let old = legacy().unwrap();
    assert_eq!(old.len(), 62);
    assert_eq!(
        old[REMOVE],
        "96fc63ebf70ab174b2f6f8eec8f8a39faaa14ced54e3762dd817dc57fee019bf"
    );
    assert_eq!(parse(&encode(&old)).unwrap(), old);
    let legacy_record = legacy_entries(ROOT);
    assert_eq!(legacy_record, entries(ROOT, "0.18.0", None));
    assert_eq!(
        owner(&legacy_record, ROOT, &sample(), VERSION, true).unwrap(),
        old
    );
    assert!(owner(&legacy_record, ROOT, &sample(), VERSION, false).is_err());
    assert!(owner(&legacy_record, ROOT, &sample(), "0.17.0", true).is_err());
    for version in ["0.17.0", "0.18.0", "0.18.1"] {
        let unknown = entries(ROOT, version, Some(&encode(&receipt())));
        assert!(owner(&unknown, ROOT, &sample(), VERSION, true).is_err());
    }
}

#[test]
fn incomplete_version_records_do_not_suggest_reinstalling_over_unknown_files() {
    let mut missing = legacy_entries(ROOT);
    let key = *missing
        .keys()
        .find(|key| key.1 == "DisplayVersion")
        .unwrap();
    missing.remove(&key);
    let mut wrong_type = legacy_entries(ROOT);
    let flag = legacy_entries(ROOT).remove(&(key.0, "NoModify")).unwrap();
    wrong_type.insert(key, flag);
    for record in [
        missing,
        wrong_type,
        entries(ROOT, "", None),
        entries(ROOT, "unknown", None),
    ] {
        for install in [true, false] {
            let advice = owner(&record, ROOT, &sample(), VERSION, install).unwrap_err();
            assert!(advice.contains("保留原目录"));
            assert!(advice.contains("便携版"));
            assert!(!advice.contains("修复"));
        }
    }
}

#[test]
fn absent_metadata_never_confers_ownership() {
    let empty = Files::new();
    assert!(owner(&Default::default(), ROOT, &sample(), VERSION, false).is_err());
    assert_eq!(
        owner(&Default::default(), ROOT, &sample(), VERSION, true).unwrap(),
        empty
    );
    assert!(plan(&empty, &sample(), &sample()).is_err());
    assert!(plan(&empty, &sample(), &legacy().unwrap()).is_err());
    assert!(
        owner(
            &entries(ROOT, "0.17.0", None),
            ROOT,
            &sample(),
            VERSION,
            true
        )
        .is_err()
    );
    assert!(
        owner(
            &entries(ROOT, VERSION, None),
            ROOT,
            &sample(),
            VERSION,
            true
        )
        .is_err()
    );
}

#[test]
fn reject_foreign_registration_version_and_stale_uninstaller() {
    let saved = entries(ROOT, VERSION, Some(&encode(&receipt())));
    assert_eq!(
        owner(&saved, ROOT, &sample(), VERSION, false).unwrap(),
        receipt()
    );
    assert!(owner(&saved, r"C:\Other", &sample(), VERSION, true).is_err());
    assert!(owner(&saved, ROOT, &sample(), "0.18.9", true).is_err());
    assert!(owner(&saved, ROOT, &sample(), "0.19.0-dev.2", false).is_err());
    assert!(owner(&saved, ROOT, &sample(), "0.19.0", true).is_ok());
    let mut changed = sample();
    changed.insert(GUI.into(), "5".repeat(64));
    assert!(owner(&saved, ROOT, &changed, VERSION, false).is_err());
    let mut altered = saved;
    altered.retain(|(_, name), _| *name != "UninstallString");
    assert!(owner(&altered, ROOT, &sample(), VERSION, true).is_err());
}

#[test]
fn reject_unknown_or_ambiguous_paths_even_when_the_record_claims_them() {
    for extra in [
        "../library",
        "README.md.",
        "readme.MD",
        "personal.txt",
        "other/settings.json",
    ] {
        let text = format!("{}{}  {extra}\n", encode(&receipt()), "d".repeat(64));
        let saved = entries(ROOT, VERSION, Some(&text));
        assert!(owner(&saved, ROOT, &sample(), VERSION, true).is_err());
    }
    assert!(files::valid_root(ROOT));
    for path in [
        r"C:\",
        r"C:\foo\..\bar",
        r"relative",
        r"C:\Example.",
        r"C:\Downloads\bad ",
    ] {
        assert!(!files::valid_root(path));
    }
}

#[test]
fn validate_ordinary_directory_and_package_names_as_strings_only() {
    for name in [
        "con",
        "PRN",
        "aux.bin",
        "NUL.log.bak",
        "com1",
        "lpt9.dat",
        "COM²",
        "LpT³ .txt",
    ] {
        assert!(!files::valid_root(&format!(r"C:\Apps\{name}\qing-zip")));
        let list = format!("{}{}  docs/{name}\n", encode(&receipt()), "d".repeat(64));
        assert!(parse(&list).is_err());
    }
    for name in [
        "2019",
        "COM10",
        "Console",
        "LPT方案",
        "Auxiliary",
        ".apps",
        "压缩 工具",
    ] {
        assert!(files::valid_root(&format!(r"C:\Apps\{name}\qing-zip")));
    }
}

fn duplicate_value(value: &winreg::RegValue<'static>) -> winreg::RegValue<'static> {
    winreg::RegValue {
        bytes: value.bytes.clone(),
        vtype: value.vtype.clone(),
    }
}

fn duplicate_entries(entries: &registration::Entries) -> registration::Entries {
    entries
        .iter()
        .map(|(&key, value)| (key, duplicate_value(value)))
        .collect()
}

/// Exercise registration::replace_with including readback and reverse writes.
/// Do not call snapshot(), replace(), main(), run() or an integration verb.
fn replace_memory(
    state: &mut registration::Entries,
    after: &registration::Entries,
    fail_at: usize,
) -> Result<()> {
    let store = std::cell::RefCell::new(duplicate_entries(state));
    let mut ordinal = 0;
    let result = registration::replace_with(
        state,
        after,
        || Ok(duplicate_entries(&store.borrow())),
        |slot, from, to| {
            let mut values = store.borrow_mut();
            assert_eq!(values.get(&slot), from.get(&slot));
            ordinal += 1;
            if ordinal == fail_at {
                return Err(std::io::Error::other("injected test failure"));
            }
            if let Some(value) = to.get(&slot) {
                values.insert(slot, duplicate_value(value));
            } else {
                values.remove(&slot);
            }
            Ok(())
        },
    );
    *state = store.into_inner();
    result
}

#[test]
fn registration_rolls_back_each_partial_write_in_both_directions() {
    let target = entries(ROOT, VERSION, Some(&encode(&receipt())));
    let empty = registration::Entries::new();
    for (before, after) in [(&empty, &target), (&target, &empty)] {
        for failure in 0..=target.len() {
            let mut state = duplicate_entries(before);
            let result = replace_memory(&mut state, after, failure);
            assert_eq!(result.is_ok(), failure == 0);
            assert_eq!(&state, if failure == 0 { after } else { before });
        }
    }
}

#[test]
fn registration_rechecks_the_complete_snapshot_and_preserves_concurrent_edits() {
    use std::cell::RefCell;
    let before = registration::Entries::new();
    let after = entries(ROOT, VERSION, Some(&encode(&receipt())));
    let other = entries(r"C:\Other", VERSION, Some(&encode(&receipt())));
    let key = (r"Software\qing-zip\Installer", "InstallDir");
    let state = RefCell::new(duplicate_entries(&before));
    let result = registration::replace_with(
        &before,
        &after,
        || {
            let mut state = state.borrow_mut();
            if !state.is_empty() {
                state.insert(key, duplicate_value(&other[&key]));
            }
            Ok(duplicate_entries(&state))
        },
        |slot, from, to| {
            let mut state = state.borrow_mut();
            if state.get(&slot) != from.get(&slot) {
                return Err(std::io::Error::other("external change"));
            }
            if let Some(value) = to.get(&slot) {
                state.insert(slot, duplicate_value(value));
            } else {
                state.remove(&slot);
            }
            Ok(())
        },
    );
    assert!(result.unwrap_err().contains("未能完整恢复"));
    let current = state.into_inner();
    assert_eq!(current.len(), 1);
    assert_eq!(current[&key], other[&key]);
}

#[test]
fn registration_rechecks_untouched_fields_and_read_errors_after_rollback() {
    use std::cell::RefCell;
    let receipt = encode(&receipt());
    let before = entries(ROOT, VERSION, Some(&receipt));
    let after = entries(ROOT, "0.19.0-dev.2", Some(&receipt));
    let other = entries(r"C:\Other", VERSION, Some(&receipt));
    let owner = (r"Software\qing-zip\Installer", "InstallDir");
    for fault in ["none", "edited", "unreadable"] {
        let mut reads = 0;
        let state = RefCell::new(duplicate_entries(&before));
        let result = registration::replace_with(
            &before,
            &after,
            || {
                reads += 1;
                if reads == 2 {
                    return Err("injected verification error".into());
                }
                if reads == 3 {
                    match fault {
                        "edited" => {
                            state
                                .borrow_mut()
                                .insert(owner, duplicate_value(&other[&owner]));
                        }
                        "unreadable" => return Err("injected rollback read error".into()),
                        _ => {}
                    }
                }
                Ok(duplicate_entries(&state.borrow()))
            },
            |slot, from, to| {
                assert_eq!(state.borrow().get(&slot), from.get(&slot));
                assert_ne!(slot, owner);
                state.borrow_mut().insert(slot, duplicate_value(&to[&slot]));
                Ok(())
            },
        );
        let error = result.unwrap_err();
        assert!(error.contains("injected verification error"));
        assert_eq!(error.contains("未能完整恢复"), fault != "none");
        assert_eq!(reads, 3);
        let mut expected = duplicate_entries(&before);
        if fault == "edited" {
            expected.insert(owner, duplicate_value(&other[&owner]));
        }
        assert_eq!(state.into_inner(), expected);
    }
}

#[test]
fn upgrades_require_a_complete_helper_generation_and_decline_unowned_targets() {
    let old = legacy().unwrap();
    let current = receipt();
    let changes = plan(&old, &current, &old).unwrap();
    assert_eq!(parse(&encode(&current)).unwrap(), current);
    for (before, after) in [
        ("obz.exe", "qzip.exe"),
        ("obz-worker.exe", "qzip-worker.exe"),
        ("runtime/zpaq/obz-zpaq.exe", "runtime/zpaq/qzip-zpaq.exe"),
    ] {
        assert!(changes.take.iter().any(|s| s == before));
        assert!(changes.put.iter().any(|s| s == after));
        let mut mixed = old.clone();
        mixed.insert(after.into(), current[after].clone());
        assert!(parse(&encode(&mixed)).is_err());
        assert!(plan(&old, &current, &mixed).is_err());
        mixed.remove(before);
        assert!(parse(&encode(&mixed)).is_err());
        let mut partial = current.clone();
        partial.remove(after);
        assert!(parse(&encode(&partial)).is_err());
        let mut edited = old.clone();
        edited.insert(before.into(), "0".repeat(64));
        let kept = plan(&old, &current, &edited).unwrap();
        assert_eq!(kept.preserved, [before]);
        assert!(!kept.take.iter().any(|s| s == before));
    }
}

#[test]
fn upgrade_handles_retired_files_and_preserves_user_content() {
    let old = legacy().unwrap();
    let new = receipt();
    let mut seen = old.clone();
    for custom in [
        "words/user.dict",
        "README.local.md",
        "settings.json",
        "runtime/7zip/license.custom",
    ] {
        seen.insert(custom.into(), "user".into());
        assert!(!may_load(custom));
    }
    seen.insert("assets/screenshots/workspace.webp".into(), "edited".into());
    let changes = plan(&old, &new, &seen).unwrap();
    assert_eq!(changes.preserved, ["assets/screenshots/workspace.webp"]);
    assert_eq!(changes.take.first().unwrap(), GUI);
    assert_eq!(changes.put.last().unwrap(), GUI);
    assert!(changes.take.iter().any(|n| n == "qing_zip_app.dll"));
    assert!(changes.put.iter().any(|n| n == "licenses/NSIS-COPYING.txt"));
    assert!(changes.take.iter().all(|n| seen.get(n) == old.get(n)));
    assert!(!changes.take.iter().any(|n| n == "runtime/7zip/7z.dll"));
}

#[test]
fn missing_file_can_be_repaired_but_user_changes_block_overwrites() {
    let new = receipt();
    for name in [GUI, REMOVE, "README.md", "runtime/nanazip/K7User.dll"] {
        let mut seen = new.clone();
        seen.remove(name);
        assert_eq!(plan(&new, &new, &seen).unwrap().put, [name]);
        seen.insert(name.into(), "user".into());
        assert!(plan(&new, &new, &seen).is_err());
        let remove = plan(&new, &Files::new(), &seen).unwrap();
        assert_eq!(remove.preserved, [name]);
        assert!(!remove.take.iter().any(|n| n == name));
    }
    for name in [
        "DXGI.dll",
        "qing-zip.exe.local",
        "runtime/7zip/Codecs",
        "runtime/python/extra.py",
        "runtime/nanazip/K7User.dll",
    ] {
        assert!(may_load(name));
    }
}

#[test]
fn preflight_checks_only_owned_removals_and_stops_before_staging() {
    let old = legacy().unwrap();
    let mut seen = old.clone();
    seen.remove("obz.exe").unwrap();
    let custom = "assets/screenshots/workspace.webp";
    seen.insert(custom.into(), "user".into());
    for next in [receipt(), Files::new()] {
        let changes = plan(&old, &next, &seen).unwrap();
        assert_eq!(
            changes.put.iter().any(|p| p == "qzip.exe"),
            !next.is_empty()
        );
        assert_eq!(changes.preserved, [custom]);
        let mut inspected = Vec::new();
        preflight(&changes, |name| {
            assert_eq!(seen.get(name), old.get(name));
            assert_ne!(name, custom);
            assert_ne!(name, "obz.exe");
            inspected.push(name.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(inspected, changes.take);
        assert!(!inspected.is_empty());
        for (index, blocked) in inspected.iter().enumerate() {
            let mut count = 0;
            let error = preflight(&changes, |name| {
                count += 1;
                if name == blocked {
                    Err("只读".into())
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
            assert_eq!(count, index + 1);
            assert!(error.contains(blocked) && error.contains("只读"));
            assert!(error.contains("尚未更改程序文件"));
        }
    }
}

#[test]
fn any_file_failure_or_registration_failure_undoes_in_reverse_order() {
    let old = legacy().unwrap();
    let new = receipt();
    let changes = plan(&old, &new, &old).unwrap();
    let count = changes.take.len() + changes.put.len();
    for failure in 0..=count {
        let mut stack = Vec::new();
        let result = switch(
            &changes,
            |a| {
                match a {
                    Action::Keep(n) | Action::Publish(n) => {
                        if stack.len() == failure {
                            return Err("busy".into());
                        }
                        stack.push(n.to_string());
                    }
                    Action::Withdraw(n) | Action::Restore(n) => assert_eq!(stack.pop().unwrap(), n),
                }
                Ok(())
            },
            || Err("registration error".into()),
        );
        assert!(result.is_err());
        assert!(stack.is_empty());
    }
}

#[test]
fn rollback_reports_conflict_and_continues_with_all_other_backups() {
    let changes = catalog::Changes {
        take: vec!["first".into(), "second".into()],
        ..Default::default()
    };
    let mut attempted = false;
    let error = switch(
        &changes,
        |a| {
            match a {
                Action::Restore("second") => return Err("already occupied".into()),
                Action::Restore("first") => attempted = true,
                _ => {}
            }
            Ok(())
        },
        || Err("failed".into()),
    )
    .unwrap_err();
    assert!(attempted);
    assert!(error.contains(PENDING));
}
