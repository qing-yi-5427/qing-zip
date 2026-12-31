use super::*;
use std::os::windows::fs::OpenOptionsExt;

fn hold(path: &Path) -> fs::File {
    // An ordinary reader permits read/write, but not renaming this file.
    fs::File::options()
        .read(true)
        .share_mode(3)
        .open(path)
        .unwrap()
}

fn start(path: &Path) -> Snapshot {
    Snapshot::fresh(Preferences::default()).save(path).unwrap();
    let mut snapshot = Snapshot::load(path).unwrap().unwrap();
    snapshot.value.editor = "next.exe".to_owned();
    snapshot
}

#[test]
fn a_reader_can_release_the_settings_file_during_backoff() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("settings.json");
    let update = start(&path);
    let mut reader = Some(hold(&path));
    update.publish(&path, |_| drop(reader.take())).unwrap();
    assert!(reader.is_none());
    assert_eq!(
        Snapshot::load(&path).unwrap().unwrap().value.editor,
        "next.exe"
    );
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
}

#[test]
fn persistent_refusal_reports_failure_without_overwriting_or_leaving_a_candidate() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("settings.json");
    let update = start(&path);
    let original = fs::read(&path).unwrap();
    let _reader = hold(&path);
    let mut attempts = Vec::new();
    let error = update
        .publish(&path, |delay| attempts.push(delay))
        .unwrap_err();
    let code = error
        .downcast_ref::<std::io::Error>()
        .unwrap()
        .raw_os_error();
    assert!(matches!(code, Some(5 | 32 | 33)));
    assert_eq!(attempts, BACKOFF_MS.map(Duration::from_millis));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
}

#[test]
fn never_retry_over_another_writers_data_or_a_moved_profile() {
    for moved in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let backup = tmp.path().join("moved.json");
        let update = start(&path);
        let before = fs::read(&path).unwrap();
        let mut reader = Some(hold(&path));
        let error = update
            .publish(&path, |_| {
                drop(reader.take().unwrap());
                if moved {
                    fs::rename(&path, &backup).unwrap();
                } else {
                    fs::write(&path, b"other version").unwrap();
                }
            })
            .unwrap_err();
        assert!(error.to_string().contains("设置文件已更改"));
        if moved {
            assert!(!path.exists());
            assert_eq!(fs::read(backup).unwrap(), before);
        } else {
            assert_eq!(fs::read(path).unwrap(), b"other version");
        }
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    }
}

#[test]
fn two_initial_snapshots_cannot_silently_replace_one_another() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("settings.json");
    let a = Snapshot::fresh(Preferences::default());
    let mut b = Snapshot::fresh(Preferences::default());
    b.value.editor = "new.exe".to_owned();
    b.save(&path).unwrap();
    assert!(a.save(&path).is_err());
    assert_eq!(
        Snapshot::load(&path).unwrap().unwrap().value.editor,
        "new.exe"
    );
}
