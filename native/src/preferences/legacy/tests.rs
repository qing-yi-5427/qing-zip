use super::*;
#[test]
fn transfers_only_preferences_for_the_app_origin() {
    let opts = rusty_leveldb::in_memory();
    let mut db = DB::open("fixture", opts).unwrap();
    db.put(
        b"_http://tauri.localhost\0\x01qing-preferences",
        b"\x01{\"theme\":\"dark\",\"sameFolder\":false}",
    )
    .unwrap();
    let mut v = vec![0];
    v.extend(r#"["C:\\样本\\😀.zip"]"#.encode_utf16().flat_map(u16::to_le_bytes));
    db.put(b"_http://tauri.localhost\0\x01qing-recent", &v)
        .unwrap();
    db.put(b"_http://elsewhere\0\x01qing-editor-path", b"\x01bad")
        .unwrap();
    let p = transfer(&mut db).unwrap();
    assert_eq!(p.theme, Scheme::Dark);
    assert!(!p.same_folder);
    assert_eq!(p.recent, [r"C:\样本\😀.zip"]);
    assert!(p.editor.is_empty());
    assert_eq!(decode(&[0, 21]), None);
}

#[test]
fn multiple_origins_never_combine_preferences() {
    let mut db = DB::open("fixture", rusty_leveldb::in_memory()).unwrap();
    db.put(
        b"_http://tauri.localhost\0\x01qing-recent",
        b"\x01[\"C:\\\\other.zip\"]",
    )
    .unwrap();
    db.put(
        b"_https://tauri.localhost\0\x01qing-preferences",
        b"\x01{\"overwrite\":\"skip\"}",
    )
    .unwrap();
    let p = transfer(&mut db).unwrap();
    assert!(p.recent.is_empty());
    assert_eq!(p.overwrite, "skip");
    db.put(b"_https://tauri.localhost\0\x01qing-preferences", &[0, 1])
        .unwrap();
    assert!(transfer(&mut db).is_err());
}

fn fixture(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fixture_with(dir, &[])
}

fn fixture_with(dir: &Path, changes: &[(&str, &str)]) -> BTreeMap<PathBuf, Vec<u8>> {
    let options = rusty_leveldb::in_memory();
    let db_path = Path::new("fixture");
    let mut db = DB::open(db_path, options.clone()).unwrap();
    for (name, v) in [
        (
            "qing-preferences",
            r#"{"theme":"dark","overwrite":"skip","sameFolder":false,"deepLimits":{"depth":4,"reserve_bytes":4294967296}}"#,
        ),
        ("qing-columns", r#"["name","size"]"#),
        (
            "qing-recent",
            r#"["G:\\History\\Book.zip","G:\\History\\Other.zip"]"#,
        ),
        (
            "qing-menu-layout",
            r#"{"tree":"hidden","status":"hidden","toolbar":"small"}"#,
        ),
        ("qing-editor-path", r"C:\Tools\Edit.exe"),
        (
            "qing-profiles",
            r#"[{"name":"7z","format":"7z","level":"9","parameters":{"method":"LZMA2"}}]"#,
        ),
        ("qing-fit-columns", "false"),
        ("qing-add-preserve-atime", "true"),
        ("qing-remember-extraction-passwords", "on"),
        ("qing-compression-times", r#"{"oa-store-mtime":"on"}"#),
    ].into_iter().chain(changes.iter().copied()) {
        let key = format!("_http://tauri.localhost\0\u{1}{name}");
        db.put(key.as_bytes(), format!("\u{1}{v}").as_bytes())
            .unwrap();
    }
    db.flush().unwrap();
    drop(db);
    fs::create_dir_all(dir).unwrap();
    let mut files = BTreeMap::new();
    for name in options.env.children(db_path).unwrap() {
        if !import_file(&name.to_string_lossy()) {
            continue;
        }
        let mut source = options
            .env
            .open_sequential_file(&db_path.join(&name))
            .unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut source, &mut bytes).unwrap();
        fs::write(dir.join(&name), &bytes).unwrap();
        files.insert(name, bytes);
    }
    assert!(files.contains_key(Path::new("CURRENT")));
    files
}

#[test]
fn first_save_merges_into_the_latest_legacy_profile_and_never_reimports_after_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join(snapshot::LOCAL);
    fixture(&dir);
    let (work, mut prefs, warning) = Store::open_at(Some(root.to_owned()), false, true);
    assert!(warning.is_none() && !prefs.recent.is_empty());
    let latest = fixture_with(
        &dir,
        &[
            ("qing-recent", "[]"),
            ("qing-editor-path", r"C:\Tools\Other.exe"),
            (
                "qing-menu-layout",
                r#"{"tree":"visible","status":"hidden","toolbar":"large"}"#,
            ),
        ],
    );
    prefs.reduce_motion = true;
    work.save(&prefs);
    drop(work);
    assert!(root.join(r"qing-zip\native\settings-v1.json").is_file());
    for (name, bytes) in latest {
        assert_eq!(fs::read(dir.join(name)).unwrap(), bytes);
    }
    fixture(&dir);
    let (_, saved, warning) = Store::open_at(Some(root.to_owned()), false, true);
    assert!(warning.is_none());
    assert!(saved.reduce_motion && saved.tree && !saved.status);
    assert!(saved.recent.is_empty());
    assert_eq!(saved.toolbar, "large");
    assert_eq!(saved.editor, r"C:\Tools\Other.exe");
    assert_eq!(saved.theme, Scheme::Dark);
}

#[test]
fn simultaneous_first_saves_keep_both_edits_and_the_latest_import() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join(snapshot::LOCAL);
    fixture(&dir);
    let window = || {
        let (store, prefs, warning) = Store::open_at(Some(root.to_owned()), false, true);
        assert!(warning.is_none());
        (store, prefs)
    };
    let (first, mut a) = window();
    let (second, mut b) = window();
    a.theme = Scheme::Light;
    b.icon_size = 226;
    fixture_with(
        &dir,
        &[("qing-recent", "[]"), ("qing-editor-path", r"C:\New.exe")],
    );
    // A stale editor confirmation cannot replace a more recent legacy choice.
    let actual = first.shared().unwrap().save_editor(&a.editor, "").unwrap();
    assert_eq!(actual, r"C:\New.exe");
    assert!(!root.join(r"qing-zip\native\settings-v1.json").exists());

    let ready = &std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for (store, prefs) in [(first, a), (second, b)] {
            scope.spawn(move || {
                let errors = store.errors.clone();
                ready.wait();
                store.save(&prefs);
                drop(store);
                assert!(errors.try_recv().is_err());
            });
        }
    });
    // Once native data has been committed, even a broken legacy database
    // must not prevent another session from reading the merged result.
    fixture_with(&dir, &[("qing-recent", "invalid")]);
    let (_, saved) = window();
    assert_eq!(saved.theme, Scheme::Light);
    assert_eq!(saved.icon_size, 226);
    assert_eq!(saved.editor, r"C:\New.exe");
    assert!(saved.recent.is_empty());
}

#[test]
fn bad_or_removed_legacy_snapshot_cannot_authorize_a_stale_first_write() {
    for removed in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join(snapshot::LOCAL);
        fixture(&dir);
        let (store, mut prefs, warning) = Store::open_at(Some(root.to_owned()), false, true);
        assert!(warning.is_none());
        let shared = store.shared().unwrap();
        if removed {
            fs::rename(&dir, root.join("held")).unwrap();
        } else {
            fixture_with(&dir, &[("qing-recent", r#""fixture-private-value""#)]);
        }
        let error = shared.save_editor(&prefs.editor, "").unwrap_err();
        assert!(!error.contains("fixture-private-value"));
        prefs.reduce_motion = true;
        store.save(&prefs);
        let errors = store.errors.clone();
        drop(store);
        assert!(!errors.try_recv().unwrap().contains("fixture-private-value"));
        assert!(!root.join(r"qing-zip\native\settings-v1.json").exists());
    }
}

#[test]
fn first_quick_launch_reads_the_same_snapshot_without_creating_a_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join(snapshot::LOCAL);
    let before = fixture(&dir);
    for read_only in [true, false] {
        let (store, p, warning) = Store::open_at(Some(root.to_owned()), read_only, true);
        assert!(warning.is_none(), "{warning:?}");
        assert!(store.loaded);
        assert_eq!(p.overwrite, "skip");
        assert!(!p.same_folder && !p.tree && !p.status && !p.fit_columns);
        assert_eq!(p.deep_limits.reserve_bytes, 4294967296);
        assert_eq!(p.deep_limits.depth, 4);
        assert_eq!(p.toolbar, "small");
        assert_eq!(p.editor, r"C:\Tools\Edit.exe");
        assert_eq!(p.profiles[0].level, Some(9));
        assert!(p.remember && p.add_preserve);
        store.save(&p);
        drop(store);
        assert_eq!(
            !read_only,
            root.join(r"qing-zip\native\settings-v1.json").exists()
        );
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), before.len());
    for (name, bytes) in before {
        assert_eq!(fs::read(dir.join(name)).unwrap(), bytes);
    }
}

#[test]
fn a_confirmed_quick_removal_preserves_the_remaining_import_and_the_old_database() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join(snapshot::LOCAL);
    let before = fixture(&dir);
    let (shell, mut prefs, warning) = Store::open_at(Some(root.to_owned()), true, true);
    assert!(warning.is_none(), "{warning:?}");
    assert_eq!(prefs.recent.len(), 2);
    shell.forget_resolved(&mut prefs, "g:/History/Book.zip");
    drop(shell);
    let (_, saved, warning) = Store::open_at(Some(root.to_owned()), false, true);
    assert!(warning.is_none(), "{warning:?}");
    assert_eq!(saved.recent, [r"G:\History\Other.zip"]);
    assert_eq!(saved.theme, Scheme::Dark);
    assert_eq!(saved.deep_limits.depth, 4);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), before.len());
    for (name, bytes) in before {
        assert_eq!(fs::read(dir.join(name)).unwrap(), bytes);
    }
}

#[test]
fn incomplete_database_never_authorizes_persistence_or_recycling() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(snapshot::LOCAL);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("000003.log"), b"old data").unwrap();
    let (store, p, error) = Store::open_at(Some(tmp.path().to_owned()), false, true);
    assert!(!store.loaded);
    assert!(error.is_some());
    store.save(&p);
    drop(store);
    assert!(!tmp.path().join("qing-zip").exists());
    assert_eq!(fs::read(dir.join("000003.log")).unwrap(), b"old data");
}
