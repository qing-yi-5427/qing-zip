//! Consume only the list of package names. All hashes, files, install
//! records and rollback operations below live in memory.
use super::*;

const ICONS: [&str; 5] = [
    "assets/icons/7z.ico",
    "assets/icons/archive.ico",
    "assets/icons/rar.ico",
    "assets/icons/tar.ico",
    "assets/icons/zip.ico",
];

fn with_icons() -> Files {
    let names = include_str!("../../native-payload.txt")
        .lines()
        .filter(|name| name.starts_with("assets/icons/"))
        .collect::<Vec<_>>();
    assert_eq!(names, ICONS);
    let mut files = receipt();
    for (n, name) in ICONS.iter().enumerate() {
        assert!(
            files
                .insert(name.to_string(), format!("{n:064x}"))
                .is_none()
        );
    }
    files
}

#[test]
fn both_generations_upgrade_but_only_the_matching_package_can_uninstall() {
    let mut current = with_icons();
    let saved = entries(ROOT, VERSION, Some(&encode(&current)));
    let next = current.clone();
    current.remove(REMOVE);
    for (record, expected) in [
        (entries(ROOT, "0.18.0", None), legacy().unwrap()),
        (entries(ROOT, VERSION, Some(&encode(&receipt()))), receipt()),
    ] {
        let old = owner(&record, ROOT, &current, VERSION, true).unwrap();
        assert_eq!(old, expected);
        let changes = plan(&old, &next, &old).unwrap();
        for icon in ICONS {
            assert!(changes.put.iter().any(|name| name == icon));
            assert!(!changes.take.iter().any(|name| name == icon));
        }
        assert!(owner(&record, ROOT, &current, VERSION, false).is_err());
    }
    assert_eq!(owner(&saved, ROOT, &current, VERSION, false).unwrap(), next);
    assert!(owner(&saved, ROOT, &sample(), VERSION, false).is_err());
    assert!(owner(&saved, ROOT, &sample(), VERSION, true).is_err());
}

#[test]
fn preserve_custom_icons_and_refuse_adoption_even_for_identical_bytes() {
    let old = receipt();
    let new = with_icons();
    for name in ICONS {
        let mut occupied = old.clone();
        occupied.insert(name.into(), new[name].clone());
        assert!(plan(&old, &new, &occupied).is_err());
        let mut seen = new.clone();
        seen.remove(name);
        assert_eq!(plan(&new, &new, &seen).unwrap().put, [name]);
        seen.insert(name.into(), "custom".into());
        seen.insert("assets/icons/personal.ico".into(), "unrelated".into());
        assert!(plan(&new, &new, &seen).is_err());
        let changes = plan(&new, &Files::new(), &seen).unwrap();
        assert_eq!(changes.preserved, [name]);
        assert!(
            !changes
                .take
                .iter()
                .any(|n| n == name || n.ends_with("personal.ico"))
        );
        assert_eq!(changes.take.len(), new.len() - 1);
    }
}

#[test]
fn failed_icon_updates_or_receipt_writes_restore_the_exact_previous_release() {
    let old = with_icons();
    let mut new = old.clone();
    for (n, name) in ICONS.iter().enumerate() {
        new.insert(name.to_string(), format!("{:064x}", 10 + n));
    }
    let before = entries(ROOT, VERSION, Some(&encode(&old)));
    let after = entries(ROOT, "0.19.0", Some(&encode(&new)));
    assert_eq!(rollback::check(&old, &new, &before, &after), 12);
}
