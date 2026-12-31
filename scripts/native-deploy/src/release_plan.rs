//! Opt-in full-package rehearsal. Python checks pinned archives and the
//! candidate receipt first, then supplies ordinary extracted bytes here.
//! This test never starts a package member or opens the actual registry.
use super::*;

const PERSONAL: [&str; 2] = ["词典/自用词典.txt", "runtime/7zip/notes.txt"];

struct Candidate {
    source: PathBuf,
    version: String,
    files: Files,
}

impl Candidate {
    fn read(work: &Path) -> Self {
        let version = fs::read_to_string(work.join("candidate.version")).unwrap();
        let files = parse(&fs::read_to_string(work.join("candidate.sha256")).unwrap()).unwrap();
        let expected: BTreeSet<_> = include_str!("../../native-payload.txt")
            .lines()
            .chain([REMOVE])
            .collect();
        assert_eq!(
            files.keys().map(String::as_str).collect::<BTreeSet<_>>(),
            expected
        );
        let source = work.join("native/$PLUGINSDIR/payload");
        assert_eq!(observed(&source, &files, &Files::new()).unwrap(), files);
        Self {
            source,
            version,
            files,
        }
    }

    fn invoke(
        &self,
        mode: Mode,
        root: &Path,
        state: &mut registration::Entries,
        fail_at: usize,
    ) -> Result<(u8, String)> {
        let mut compiled = self.files.clone();
        // Setup generates the uninstaller separately. deploy() reads its
        // digest from the staged file, just as it will during installation.
        compiled.remove(REMOVE).unwrap();
        deploy(
            mode,
            root.to_str().unwrap(),
            &self.source,
            &self.version,
            compiled,
            &duplicate_entries(state),
            |next| replace_memory(state, next, fail_at),
        )
    }
}

fn verify(root: &Path, old: &Files, new: &Files, expected: &Files) {
    assert_eq!(&observed(root, old, new).unwrap(), expected);
    assert!(!root.join(PENDING).try_exists().unwrap());
    for name in PERSONAL {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"keep");
    }
    assert_eq!(
        fs::read(root.parent().unwrap().join("outside.txt")).unwrap(),
        b"outside"
    );
}

#[test]
#[ignore = "Use scripts/check-native-upgrade.py with pinned local packages"]
fn pinned_release() {
    let work = std::env::temp_dir();
    assert_eq!(
        work,
        PathBuf::from(std::env::var_os("QING_DEPLOY_REHEARSAL").unwrap())
    );
    assert!(
        work.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("qing-native-upgrade-")
    );
    assert!(work.is_absolute() && files::directory(&work, false).unwrap());
    let package = Candidate::read(&work);
    reinstall_with_remnants(&package);
    let new = &package.files;
    let old = legacy().unwrap();
    let empty = Files::new();
    let temp = Scratch::new();
    let root = temp.target();
    // The private target is always allocated by Scratch, never passed in.
    for (name, hash) in &old {
        files::copy(
            &work.join("legacy/installed").join(name),
            &root.join(name),
            hash,
        )
        .unwrap();
    }
    for name in PERSONAL {
        write(&root, name, "keep");
    }
    write(root.parent().unwrap(), "outside.txt", "outside");
    let check = |expected| verify(&root, &old, new, expected);
    check(&old);
    let before = legacy_entries(root.to_str().unwrap());
    let after = record(&root, &package.version, new);
    let absent = registration::Entries::new();
    let mut report = fs::File::create_new(work.join("checks.txt")).unwrap();
    writeln!(
        report,
        "upgrade_faults={}",
        rollback::check(&old, new, &before, &after)
    )
    .unwrap();
    writeln!(
        report,
        "install_faults={}",
        rollback::check(&empty, new, &absent, &after)
    )
    .unwrap();
    writeln!(
        report,
        "remove_faults={}",
        rollback::check(new, &empty, &after, &absent)
    )
    .unwrap();
    let mut state = registration::Entries::new();
    // An unregistered portable copy cannot be adopted as an installation.
    let error = package
        .invoke(Mode::Install, &root, &mut state, 0)
        .unwrap_err();
    assert!(error.contains("不会覆盖"), "{error}");
    assert_eq!(state, absent);
    check(&old);
    writeln!(report, "unowned_refused=1").unwrap();
    let crypto = "runtime/python/libcrypto-3.dll";
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(crypto);
    let digest = files::observed(&fixture).unwrap().unwrap();
    files::copy(&fixture, &root.join(crypto), &digest).unwrap();
    state = duplicate_entries(&before);
    let error = package
        .invoke(Mode::Install, &root, &mut state, 2)
        .unwrap_err();
    assert!(error.contains("injected test failure"), "{error}");
    assert_eq!(state, before);
    check(&old);
    assert_eq!(files::observed(&root.join(crypto)).unwrap(), Some(digest));
    writeln!(report, "upgrade_restored={}", old.len()).unwrap();
    let success = (0, String::new());
    assert_eq!(
        package.invoke(Mode::Install, &root, &mut state, 0).unwrap(),
        success
    );
    assert_eq!(state, after);
    check(new);
    assert!(!root.join(crypto).exists());
    writeln!(report, "upgraded={}", new.len()).unwrap();
    // If the entry point is missing, optional integration commands cannot run.
    let moved = temp.path.join("held-copy.bin");
    files::move_checked(&root.join(GUI), &moved, &new[GUI]).unwrap();
    let (code, message) = package.invoke(Mode::Check, &root, &mut state, 0).unwrap();
    assert_eq!(code, 2);
    assert!(message.contains("跳过"));
    assert_eq!(state, after);
    assert_eq!(
        package.invoke(Mode::Install, &root, &mut state, 0).unwrap(),
        success
    );
    assert_eq!(files::observed(&moved).unwrap().as_ref(), new.get(GUI));
    assert_eq!(state, after);
    check(new);
    writeln!(report, "missing_gui_precheck={code}").unwrap();
    writeln!(report, "repaired={}", new.len()).unwrap();
    assert_eq!(
        package.invoke(Mode::Check, &root, &mut state, 0).unwrap(),
        success
    );
    let error = package
        .invoke(Mode::Remove, &root, &mut state, 2)
        .unwrap_err();
    assert!(error.contains("injected test failure"), "{error}");
    assert_eq!(state, after);
    check(new);
    writeln!(report, "remove_restored={}", new.len()).unwrap();
    assert_eq!(
        package.invoke(Mode::Remove, &root, &mut state, 0).unwrap(),
        success
    );
    assert_eq!(state, absent);
    check(&empty);
    writeln!(report, "removed={}", new.len()).unwrap();
    assert_eq!(
        package.invoke(Mode::Install, &root, &mut state, 0).unwrap(),
        success
    );
    assert_eq!(state, after);
    check(new);
    writeln!(report, "reinstalled={}", new.len()).unwrap();
    writeln!(report, "preserved_sentinels={}", PERSONAL.len() + 1).unwrap();
}

fn reinstall_with_remnants(package: &Candidate) {
    let temp = Scratch::new();
    let root = temp.target();
    let mut state = registration::Entries::new();
    let mut expected = Files::new();
    retired_python::include_verified(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        &mut expected,
        &package.files,
    )
    .unwrap();
    assert!(expected.contains_key("runtime/python/libcrypto-3.dll"));
    assert!(expected.contains_key("runtime/python/libssl-3.dll"));
    for (name, hash) in &expected {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(name);
        files::copy(&fixture, &root.join(name), hash).unwrap();
    }
    write(&root, "runtime/python/notes.txt", "keep");
    let error = package
        .invoke(Mode::Install, &root, &mut state, 2)
        .unwrap_err();
    assert!(error.contains("injected test failure"), "{error}");
    assert!(state.is_empty());
    assert_eq!(
        observed(&root, &expected, &package.files).unwrap(),
        expected
    );
    let (code, notice) = package.invoke(Mode::Install, &root, &mut state, 0).unwrap();
    assert_eq!(code, 0);
    assert!(notice.contains("qing-zip-legacy-python"));
    assert_eq!(
        observed(&root, &expected, &package.files).unwrap(),
        package.files
    );
    let backup = root.join("qing-zip-legacy-python");
    assert_eq!(
        observed(&backup, &expected, &Files::new()).unwrap(),
        expected
    );
    assert_eq!(
        fs::read(root.join("runtime/python/notes.txt")).unwrap(),
        b"keep"
    );
    assert_eq!(
        package.invoke(Mode::Check, &root, &mut state, 0).unwrap().0,
        0
    );
}
