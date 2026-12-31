//! Test the real catalog, copy, switch and rollback paths together.
//! Ordinary test fixtures use inert text. The ignored release rehearsal also
//! checks package bytes, never as a program. Registration stays in memory.
use super::*;
#[path = "release_plan.rs"]
mod release_plan;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const NEW: &str = "0.19.0-dev.2";
const ENGINE: &str = "runtime/7zip/7z.dll";
const RETIRED: &str = "qing_zip_app.dll";

struct Scratch {
    path: PathBuf,
    canonical: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let parent = std::env::temp_dir();
        assert!(parent.is_absolute() && files::directory(&parent, false).unwrap());
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let id = COUNT.fetch_add(1, Ordering::Relaxed);
        let leaf = format!("qing-deploy-fixture-{}-{stamp}-{id}", std::process::id());
        let path = parent.join(&leaf);
        fs::create_dir(&path).unwrap();
        let canonical = parent.canonicalize().unwrap().join(leaf);
        assert_eq!(path.canonicalize().unwrap(), canonical);
        Self { path, canonical }
    }

    fn target(&self) -> PathBuf {
        let path = self.path.join("青 压缩").join("qing-zip");
        assert!(files::valid_root(path.to_str().unwrap()));
        assert!(files::directory(&path, true).unwrap());
        path
    }

    fn payload(&self, version: &str) -> (PathBuf, Files) {
        let path = self.path.join(version);
        let mut record = Files::new();
        let mut names = vec![GUI, REMOVE, ENGINE, "README.md"];
        if version == VERSION {
            names.extend([
                RETIRED,
                "obz.exe",
                "obz-worker.exe",
                "runtime/zpaq/obz-zpaq.exe",
            ]);
        } else {
            names.extend(["qzip.exe", "qzip-worker.exe", "runtime/zpaq/qzip-zpaq.exe"]);
        }
        for name in names {
            let value = format!("Test data only. {name} {version}");
            write(&path, name, &value);
            let digest = files::observed(&path.join(name)).unwrap().unwrap();
            record.insert(name.to_owned(), digest);
        }
        (path, record)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // This process created this exact ordinary directory. Never follow a
        // replacement to an unrelated path while cleaning up a failed test.
        if self.path.canonicalize().ok().as_ref() == Some(&self.canonical)
            && files::directory(&self.path, false) == Ok(true)
        {
            fs::remove_dir_all(&self.path).unwrap();
        }
    }
}

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::File::create_new(path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}

fn record(root: &Path, version: &str, files: &Files) -> registration::Entries {
    entries(root.to_str().unwrap(), version, Some(&encode(files)))
}

fn owned(
    root: &Path,
    state: &registration::Entries,
    version: &str,
    new: &Files,
    install: bool,
) -> Files {
    let mut current = new.clone();
    current.remove(REMOVE);
    owner(state, root.to_str().unwrap(), &current, version, install).unwrap()
}

fn apply(
    root: &Path,
    payload: &Path,
    old: &Files,
    new: &Files,
    change: impl FnOnce() -> Result<()>,
) -> Result<String> {
    let seen = observed(root, old, new)?;
    let changes = plan(old, new, &seen)?;
    if !new.is_empty() {
        check_modules(root, &seen, old)?;
    } else {
        for name in &changes.take {
            files::preflight_removal(&root.join(name))?;
        }
    }
    update::apply(root, payload, old, new, &changes, || {
        if !new.is_empty() {
            let current = observed(root, new, &Files::new())?;
            assert_eq!(current, *new);
            check_modules(root, &current, new)?;
        }
        change()
    })
}

#[test]
fn upgrade_remove_and_reinstall_leave_personal_files_alone() {
    let temp = Scratch::new();
    let root = temp.target();
    let (first, old) = temp.payload(VERSION);
    let (second, new) = temp.payload(NEW);
    let empty = Files::new();
    let mut state = registration::Entries::new();
    let initial = record(&root, VERSION, &old);
    let next = record(&root, NEW, &new);
    let user = [
        "词典/自用词典.txt",
        "portable/settings.json",
        "runtime/7zip/notes.txt",
    ];
    apply(&root, &first, &empty, &old, || {
        replace_memory(&mut state, &initial, 0)
    })
    .unwrap();
    assert_eq!(state, initial);
    for name in user {
        write(&root, name, "keep");
    }
    assert_eq!(owned(&root, &state, NEW, &new, true), old);
    apply(&root, &second, &old, &new, || {
        replace_memory(&mut state, &next, 0)
    })
    .unwrap();
    assert_eq!(state, next);
    assert!(!root.join(RETIRED).exists());
    for retired in ["obz.exe", "obz-worker.exe", "runtime/zpaq/obz-zpaq.exe"] {
        assert!(!root.join(retired).exists());
    }
    assert_eq!(owned(&root, &state, NEW, &new, false), new);
    apply(&root, &second, &new, &empty, || {
        replace_memory(&mut state, &registration::Entries::new(), 0)
    })
    .unwrap();
    assert!(state.is_empty());
    assert!(observed(&root, &empty, &new).unwrap().is_empty());
    assert!(!root.join(PENDING).exists());
    apply(&root, &second, &empty, &new, || {
        replace_memory(&mut state, &next, 0)
    })
    .unwrap();
    for name in user {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"keep");
    }
    assert_eq!(state, next);
    assert!(!root.join(PENDING).exists());
}

#[test]
fn partial_registration_failure_restores_files_and_record() {
    let temp = Scratch::new();
    let root = temp.target();
    let (first, old) = temp.payload(VERSION);
    let (second, new) = temp.payload(NEW);
    let mut state = record(&root, VERSION, &old);
    apply(&root, &first, &Files::new(), &old, || Ok(())).unwrap();
    for target in [new, Files::new()] {
        let after = if target.is_empty() {
            registration::Entries::new()
        } else {
            record(&root, NEW, &target)
        };
        let err = apply(&root, &second, &old, &target, || {
            replace_memory(&mut state, &after, 2)
        })
        .unwrap_err();
        assert!(err.contains("injected test failure"), "{err}");
        assert_eq!(state, record(&root, VERSION, &old));
        assert_eq!(observed(&root, &old, &target).unwrap(), old);
        assert!(!root.join(PENDING).exists());
    }
}

#[test]
fn corrupt_payload_or_stale_work_area_leaves_previous_version_intact() {
    let temp = Scratch::new();
    let root = temp.target();
    let (first, old) = temp.payload(VERSION);
    let (second, new) = temp.payload(NEW);
    apply(&root, &first, &Files::new(), &old, || Ok(())).unwrap();
    fs::write(second.join(GUI), b"damaged").unwrap();
    let error = apply(&root, &second, &old, &new, || panic!()).unwrap_err();
    assert!(error.contains("内容校验失败"), "{error}");
    assert!(!root.join(PENDING).exists());
    write(&root, ".qing-zip.pending/note", "retain");
    let error = apply(&root, &second, &old, &new, || panic!()).unwrap_err();
    assert!(error.contains("暂存目录"), "{error}");
    assert_eq!(
        fs::read(root.join(PENDING).join("note")).unwrap(),
        b"retain"
    );
    assert_eq!(observed(&root, &old, &new).unwrap(), old);
}

#[test]
fn repair_missing_file_but_preserve_local_edits_and_unexpected_components() {
    let temp = Scratch::new();
    let root = temp.target();
    let (source, files) = temp.payload(NEW);
    let empty = Files::new();
    apply(&root, &source, &empty, &files, || Ok(())).unwrap();
    fs::remove_file(root.join(ENGINE)).unwrap();
    apply(&root, &source, &files, &files, || Ok(())).unwrap();
    assert_eq!(observed(&root, &empty, &files).unwrap(), files);
    write(&root, "runtime/7zip/extra.dll", "keep");
    let err = apply(&root, &source, &files, &files, || panic!()).unwrap_err();
    assert!(err.contains("extra.dll"), "{err}");
    fs::write(root.join("README.md"), b"my changes").unwrap();
    let err = apply(&root, &source, &files, &files, || panic!()).unwrap_err();
    assert!(err.contains("README.md"), "{err}");
    let note = apply(&root, &source, &files, &empty, || Ok(())).unwrap();
    assert!(note.contains("README.md"), "{note}");
    assert_eq!(fs::read(root.join("README.md")).unwrap(), b"my changes");
    assert_eq!(
        fs::read(root.join("runtime/7zip/extra.dll")).unwrap(),
        b"keep"
    );
    assert!(!root.join(PENDING).exists());
}

#[test]
fn retired_python_upgrade_is_exact_and_reversible() {
    let temp = Scratch::new();
    let root = temp.target();
    let (source, new) = temp.payload(NEW);
    let mut old = legacy().unwrap();
    let name = "runtime/python/libcrypto-3.dll";
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name);
    let digest = files::observed(&fixture).unwrap().unwrap();
    files::copy(&fixture, &root.join(name), &digest).unwrap();
    let before = observed(&root, &old, &new).unwrap();
    let error = check_modules(&root, &before, &old).unwrap_err();
    assert!(error.contains(name), "{error}");
    retired_python::include_verified(&root, &mut old, &new).unwrap();
    assert_eq!(old.get(name), Some(&digest));
    let err = apply(&root, &source, &old, &new, || Err("rollback".into())).unwrap_err();
    assert!(err.contains("rollback"), "{err}");
    assert_eq!(files::observed(&root.join(name)).unwrap(), Some(digest));
    apply(&root, &source, &old, &new, || Ok(())).unwrap();
    assert!(!root.join(name).exists());
    write(&root, name, "user copy");
    let mut other = legacy().unwrap();
    retired_python::include_verified(&root, &mut other, &new).unwrap();
    assert!(!other.contains_key(name));
    assert!(check_modules(&root, &new, &new).unwrap_err().contains(name));
    assert_eq!(fs::read(root.join(name)).unwrap(), b"user copy");
}

#[test]
fn reinstall_after_uninstall_preserves_orphans_and_rolls_back() {
    let temp = Scratch::new();
    let root = temp.target();
    let (source, mut new) = temp.payload(NEW);
    new.remove(REMOVE);
    let empty = registration::Entries::new();
    let run = |fail| {
        deploy(
            Mode::Install,
            root.to_str().unwrap(),
            &source,
            NEW,
            new.clone(),
            &empty,
            |entries| {
                if fail {
                    return Err("registration failed".into());
                }
                let installed = owned(&root, entries, NEW, &new, true);
                assert!(!installed.contains_key("runtime/python/libcrypto-3.dll"));
                Ok(())
            },
        )
    };
    let name = "runtime/python/libcrypto-3.dll";
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name);
    let digest = files::observed(&fixture).unwrap().unwrap();
    files::copy(&fixture, &root.join(name), &digest).unwrap();
    write(&root, "runtime/python/notes.txt", "keep");
    write(&root, "qing-zip-legacy-python/notes.txt", "prior backup");
    let error = run(true).unwrap_err();
    assert!(error.contains("registration failed"), "{error}");
    assert_eq!(
        files::observed(&root.join(name)).unwrap().as_ref(),
        Some(&digest)
    );
    assert!(!root.join(GUI).exists());
    assert!(!root.join(PENDING).exists());
    let (code, notice) = run(false).unwrap();
    assert_eq!(code, 0);
    assert!(notice.contains("qing-zip-legacy-python-2"), "{notice}");
    assert!(!root.join(name).exists());
    assert_eq!(
        files::observed(&root.join("qing-zip-legacy-python-2").join(name)).unwrap(),
        Some(digest)
    );
    assert_eq!(
        fs::read(root.join("runtime/python/notes.txt")).unwrap(),
        b"keep"
    );
    assert_eq!(
        fs::read(root.join("qing-zip-legacy-python/notes.txt")).unwrap(),
        b"prior backup"
    );
}

#[test]
fn reinstall_rejects_changed_or_unrecognized_python_before_moving_anything() {
    for name in ["runtime/python/libcrypto-3.dll", "runtime/python/extra.pyd"] {
        let temp = Scratch::new();
        let root = temp.target();
        let (source, mut new) = temp.payload(NEW);
        new.remove(REMOVE);
        let other = "runtime/python/libssl-3.dll";
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(other);
        let digest = files::observed(&fixture).unwrap().unwrap();
        files::copy(&fixture, &root.join(other), &digest).unwrap();
        write(&root, name, "not shipped");
        let error = deploy(
            Mode::Install,
            root.to_str().unwrap(),
            &source,
            NEW,
            new,
            &registration::Entries::new(),
            |_| panic!("unexpected registration"),
        )
        .unwrap_err();
        assert!(error.contains(name), "{error}");
        assert_eq!(fs::read(root.join(name)).unwrap(), b"not shipped");
        assert_eq!(files::observed(&root.join(other)).unwrap(), Some(digest));
        assert!(!root.join("qing-zip-legacy-python").exists());
        assert!(!root.join(PENDING).exists());
    }
}
