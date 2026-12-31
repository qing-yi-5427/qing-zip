//! One opt-in test in the copied simulation module. No setup, registry,
//! shortcut, uninstaller or integration entry point is invoked.
use super::*;
use registration::Entries;
use std::cell::{Cell, RefCell};

const V: &str = "0.20.0";
const NOTES: &str = "licenses/THIRD-PARTY-NOTICES.txt";
const PERSONAL: [&str; 3] = [
    "词典/自用词典.txt",
    "portable/settings.json",
    "runtime/7zip/notes.txt",
];

struct Package {
    source: PathBuf,
    files: Files,
}

impl Package {
    fn read(work: &Path, tag: &str) -> Self {
        let source = work.join(tag).join("$PLUGINSDIR/payload");
        let list = fs::read_to_string(work.join(format!("{tag}.sha256"))).unwrap();
        let files = parse(&list).unwrap();
        assert_eq!(files.len(), 67);
        assert_eq!(
            files.keys().map(String::as_str).collect::<BTreeSet<_>>(),
            include_str!("../../native-payload.txt")
                .lines()
                .chain([REMOVE])
                .collect()
        );
        assert_eq!(observed(&source, &files, &Files::new()).unwrap(), files);
        Self { source, files }
    }

    fn invoke(
        &self,
        root: &Path,
        state: &mut Entries,
        mode: Mode,
        fault: &str,
    ) -> (Result<(u8, String)>, Vec<String>) {
        let mut compiled = self.files.clone();
        compiled.remove(REMOVE).unwrap();
        files::arm(root, fault);
        let result = deploy(
            mode,
            root.to_str().unwrap(),
            &self.source,
            V,
            compiled,
            &duplicate_entries(state),
            |after| {
                assert!(
                    mode == Mode::Install,
                    "check or stale removal reached registration"
                );
                assert_eq!(*after, record(root, V, &self.files));
                match fault {
                    "record|write" => replace_memory(state, after, 1),
                    "record|readback" => readback_error(state, after),
                    _ => replace_memory(state, after, 0),
                }
            },
        );
        (result, files::finish())
    }
}

// Force failure *after* the only changed slot was written. Require a genuine
// reverse write and the complete before-state verification that follows it.
fn readback_error(state: &mut Entries, after: &Entries) -> Result<()> {
    let store = RefCell::new(duplicate_entries(state));
    let reads = Cell::new(0);
    let mut writes = 0;
    let result = registration::replace_with(
        state,
        after,
        || {
            reads.set(reads.get() + 1);
            if reads.get() == 2 {
                assert_eq!(*store.borrow(), *after);
                return Err("injected readback failure".into());
            }
            Ok(duplicate_entries(&store.borrow()))
        },
        |slot, from, to| {
            writes += 1;
            assert_eq!(slot.1, "NativePackageFiles");
            let mut entries = store.borrow_mut();
            assert_eq!(entries.get(&slot), from.get(&slot));
            entries.insert(slot, duplicate_value(&to[&slot]));
            Ok(())
        },
    );
    *state = store.into_inner();
    assert_eq!((reads.get(), writes), (3, 2));
    result
}

fn names(root: &Path, dir: &Path, found: &mut BTreeSet<String>) {
    for item in fs::read_dir(dir).unwrap() {
        let item = item.unwrap();
        let file = item.path();
        if item.file_type().unwrap().is_dir() {
            assert!(files::directory(&file, false).unwrap());
            names(root, &file, found);
        } else {
            assert!(item.file_type().unwrap().is_file());
            let name = file
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            assert!(found.insert(name));
        }
    }
}

fn check(root: &Path, expected: &Files, state: &Entries, expected_state: &Entries) {
    assert_eq!(state, expected_state);
    assert_eq!(observed(root, expected, &Files::new()).unwrap(), *expected);
    assert!(!root.join(PENDING).try_exists().unwrap());
    let mut found = BTreeSet::new();
    names(root, root, &mut found);
    assert_eq!(
        found,
        expected
            .keys()
            .cloned()
            .chain(PERSONAL.map(String::from))
            .collect()
    );
    for name in PERSONAL {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"keep");
    }
    assert_eq!(
        fs::read(root.parent().unwrap().join("outside.txt")).unwrap(),
        b"outside"
    );
}

#[test]
#[ignore = "Only the verified AB23 and AB25 private rehearsal"]
fn ab23_to_ab25() {
    let work = std::env::temp_dir();
    assert_eq!(
        work,
        PathBuf::from(std::env::var_os("QING_SAME_VERSION").unwrap())
    );
    assert!(work.is_absolute() && files::directory(&work, false).unwrap());
    assert_eq!(work.file_name().unwrap(), "ordinary");
    let trial = work.parent().unwrap();
    assert_eq!(
        trial.join("copy/native-deploy"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
    );
    let case = trial.parent().unwrap();
    assert!(case.parent().unwrap().ends_with("evidence/same-ab23-ab25"));
    let old = Package::read(&work, "ab23");
    let new = Package::read(&work, "ab25");
    let temp = Scratch::new();
    let root = temp.target();
    for (name, hash) in &old.files {
        files::copy(&old.source.join(name), &root.join(name), hash).unwrap();
    }
    for name in PERSONAL {
        write(&root, name, "keep");
    }
    write(root.parent().unwrap(), "outside.txt", "outside");
    let before = record(&root, V, &old.files);
    let after = record(&root, V, &new.files);
    assert_eq!(before.len(), 11);
    assert_eq!(after.len(), 11);
    let changed: Vec<_> = before
        .keys()
        .filter(|k| before.get(*k) != after.get(*k))
        .map(|k| k.1)
        .collect();
    assert_eq!(changed, ["NativePackageFiles"]);
    let mut state = duplicate_entries(&before);
    check(&root, &old.files, &state, &before);
    assert_eq!(owned(&root, &state, V, &new.files, true), old.files);
    let steps = plan(&old.files, &new.files, &old.files).unwrap();
    assert_eq!(steps.take, [GUI, REMOVE, NOTES]);
    assert_eq!(steps.put, [REMOVE, NOTES, GUI]);
    assert!(steps.preserved.is_empty());
    let mut report = fs::File::create_new(work.join("checks.tsv")).unwrap();
    let mut log = |case: &str, trace: &[String]| {
        writeln!(report, "{case}\t{}", trace.join(";")).unwrap();
    };
    log("baseline", &[]);
    let faults = steps
        .put
        .iter()
        .map(|n| format!("stage|{n}"))
        .chain(steps.take.iter().map(|n| format!("backup|{n}")))
        .chain(steps.put.iter().map(|n| format!("publish|{n}")))
        .chain(["record|write".to_owned(), "record|readback".to_owned()]);
    for fault in faults {
        let (result, trace) = new.invoke(&root, &mut state, Mode::Install, &fault);
        let error = result.unwrap_err();
        let expected = match fault.as_str() {
            "record|write" => "injected test failure".to_string(),
            "record|readback" => "injected readback failure".to_string(),
            _ => format!("injected file failure {fault}"),
        };
        assert!(
            error.contains(&expected) && !error.contains("未能"),
            "{error}"
        );
        check(&root, &old.files, &state, &before);
        log(&fault, &trace);
    }

    let (result, trace) = new.invoke(&root, &mut state, Mode::Install, "");
    assert_eq!(result.unwrap(), (0, String::new()));
    check(&root, &new.files, &state, &after);
    log("retry", &trace);
    for (case, mode) in [("old-check", Mode::Check), ("old-remove", Mode::Remove)] {
        let (result, trace) = old.invoke(&root, &mut state, mode, "");
        let message = result.unwrap_err();
        assert!(message.contains("卸载程序与当前版本不匹配"), "{message}");
        assert!(trace.is_empty());
        check(&root, &new.files, &state, &after);
        log(case, &trace);
    }
    let held = temp.path.join("held-gui.bin");
    files::move_checked(&root.join(GUI), &held, &new.files[GUI]).unwrap();
    let mut missing = new.files.clone();
    missing.remove(GUI).unwrap();
    let (result, trace) = new.invoke(&root, &mut state, Mode::Check, "");
    let (code, text) = result.unwrap();
    assert!(code == 2 && text.contains("跳过") && trace.is_empty());
    check(&root, &missing, &state, &after);
    log("missing-check", &trace);
    let (result, trace) = new.invoke(&root, &mut state, Mode::Install, "publish|qing-zip.exe");
    assert!(
        result
            .unwrap_err()
            .contains("injected file failure publish|qing-zip.exe")
    );
    check(&root, &missing, &state, &after);
    log("repair-publish-fault", &trace);
    let (result, trace) = new.invoke(&root, &mut state, Mode::Install, "");
    assert_eq!(result.unwrap(), (0, String::new()));
    assert_eq!(files::observed(&held).unwrap().as_ref(), new.files.get(GUI));
    check(&root, &new.files, &state, &after);
    log("repair", &trace);
    for (case, mode) in [
        ("current-check", Mode::Check),
        ("idempotent", Mode::Install),
    ] {
        let (result, trace) = new.invoke(&root, &mut state, mode, "");
        assert_eq!(result.unwrap(), (0, String::new()));
        assert!(trace.is_empty());
        check(&root, &new.files, &state, &after);
        log(case, &trace);
    }
}
