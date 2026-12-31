use super::retained_edits;
use crate::edit_copies::{forget_many, remember, root, save_retained_file, CopyRecord};
use std::{
    fs,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

fn ordinary(path: &Path, content: &[u8], modified: u64) {
    fs::write(path, content).unwrap();
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(modified))
        .unwrap();
}

#[test]
fn same_member_orders_by_modification_then_registration_and_exports_only_the_reviewed_copy() {
    let _registry = crate::jobs::test_registry_guard();
    let index_root = root().unwrap();
    let fixture = tempfile::tempdir_in(&index_root).unwrap();
    let create = |sub: &str, data: &[u8], modified| {
        let dir = fixture.path().join(sub);
        fs::create_dir(&dir).unwrap();
        let path = dir.join("报告.txt");
        ordinary(&path, data, modified);
        let record = CopyRecord {
            path: path.display().to_string(),
            parent: "外层.zip › 内层.zip".into(),
            member: "报告.txt".into(),
            nested: None,
        };
        remember(record.clone()).unwrap();
        record.path
    };
    // The most recently modified copy was registered first. The two older
    // files have exactly the same displayed time, size and archive member.
    let time = 1_710_000_000;
    let newest = create("a", b"latest", time + 60);
    let oldest = create("b", b"one", time);
    let middle = create("c", b"two", time);
    let index = index_root.join("index.json");
    let original = fs::read(&index).unwrap();
    let listed: Vec<_> = retained_edits()
        .unwrap()
        .into_iter()
        .filter(|v| Path::new(&v.path).starts_with(fixture.path()))
        .collect();
    assert_eq!(listed.len(), 3);
    assert_eq!(listed[0].path, newest);
    assert_eq!(listed[1].path, middle);
    assert_eq!(listed[2].path, oldest);
    assert_eq!(listed[0].modified_ms, Some((time + 60) as i64 * 1_000));
    assert_eq!(listed[0].bytes, Some(6));
    assert_eq!(listed[1].modified_ms, listed[2].modified_ms);
    assert_eq!(listed[1].bytes, Some(3));
    assert_eq!(listed[2].bytes, Some(3));
    for item in &listed {
        assert!(item.readable && !item.nested);
        assert_eq!(item.origin(), "外层.zip › 内层.zip › 报告.txt");
        let token: serde_json::Value = serde_json::from_str(&item.selection).unwrap();
        assert_eq!(token["path"], item.path);
        assert!(token["selected_revision"].is_string());
        assert!(token.get("modified_ms").is_none());
        assert_eq!(serde_json::to_value(item).unwrap().as_object().unwrap().len(), 4);
    }
    let target = fixture.path().join("selected.txt");
    save_retained_file(listed[1].selection.clone(), target.display().to_string()).unwrap();
    assert_eq!(fs::read(target).unwrap(), b"two");
    ordinary(Path::new(&oldest), b"new", time);
    let refused = fixture.path().join("unchanged-name.txt");
    assert!(save_retained_file(listed[2].selection.clone(), refused.display().to_string()).is_err());
    assert!(!refused.exists());
    assert_eq!(fs::read(&newest).unwrap(), b"latest");
    assert_eq!(fs::read(&middle).unwrap(), b"two");
    assert_eq!(fs::read(&oldest).unwrap(), b"new");
    assert_eq!(fs::read(index).unwrap(), original);
    forget_many(&[&newest, &middle, &oldest]).unwrap();
}
