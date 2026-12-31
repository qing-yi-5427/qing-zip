//! Ordinary file regressions. Compare published bytes, not only command exit codes.
#![cfg(windows)]
use qzip_core::{
    engine::{self, EngineOptions},
    operations::{execute, Request},
};
use std::{fs, io::Write, path::Path};
use zip::write::SimpleFileOptions;

fn path(p: &Path) -> String {
    p.to_str().unwrap().to_owned()
}

fn zip_at(target: &Path, members: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(fs::File::create(target).unwrap());
    for &(name, data) in members {
        if name.ends_with('/') {
            zip.add_directory(name, SimpleFileOptions::default())
                .unwrap();
        } else {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
    }
    zip.finish().unwrap();
}

#[test]
fn stale_archive_selection_never_deletes_new_children() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("collection.zip");
    zip_at(
        &p,
        &[("docs/", b""), ("docs/a.txt", b"seen"), ("keep", b"k")],
    );
    let listing = execute(Request {
        operation: "list".into(),
        path: path(&p),
        capture_revision: true,
        ..Default::default()
    })
    .unwrap();
    let revision = listing["archive_revision"].as_str().unwrap();
    assert!(!revision.is_empty());
    let remove = |version: &str| {
        execute(Request {
            path: path(&p),
            operation: "delete".into(),
            inputs: vec!["docs/".into()],
            options: EngineOptions {
                reviewed_archive: Some(version.into()),
                ..Default::default()
            },
            ..Default::default()
        })
    };
    // Both a different object and an in-place replacement with restored mtime.
    let time = fs::metadata(&p).unwrap().modified().unwrap();
    let size = fs::metadata(&p).unwrap().len();
    zip_at(
        &p,
        &[("docs/", b""), ("docs/a.txt", b"edit"), ("keep", b"k")],
    );
    fs::File::options()
        .write(true)
        .open(&p)
        .unwrap()
        .set_modified(time)
        .unwrap();
    assert_eq!(fs::metadata(&p).unwrap().len(), size);
    let changed = fs::read(&p).unwrap();
    assert!(remove(revision).unwrap_err().contains("刷新"));
    assert_eq!(fs::read(&p).unwrap(), changed);
    fs::rename(&p, tmp.path().join("previous.zip")).unwrap();
    zip_at(
        &p,
        &[
            ("docs/", b""),
            ("docs/a.txt", b"edit"),
            ("docs/new.txt", b"new"),
            ("keep", b"k"),
        ],
    );
    let changed = fs::read(&p).unwrap();
    assert!(remove(revision).unwrap_err().contains("刷新"));
    assert_eq!(fs::read(&p).unwrap(), changed);
    let fresh = execute(Request {
        operation: "list".into(),
        path: path(&p),
        capture_revision: true,
        ..Default::default()
    })
    .unwrap();
    remove(fresh["archive_revision"].as_str().unwrap()).unwrap();
    let remaining = engine::list(&path(&p), &Default::default()).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].name, "keep");
}

#[test]
fn file_directory_conflict_preserves_original_in_both_directions() {
    for format in ["zip", "7z", "tar"] {
        for folder_first in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let folder = tmp.path().join("project");
            let file = tmp.path().join("incoming/project");
            fs::create_dir(&folder).unwrap();
            fs::create_dir(file.parent().unwrap()).unwrap();
            fs::write(folder.join("inside.txt"), "inside").unwrap();
            fs::write(&file, "incoming").unwrap();
            let (first, second) = if folder_first {
                (&folder, &file)
            } else {
                (&file, &folder)
            };
            let p = tmp.path().join(format!("original.{format}"));
            let opts = EngineOptions::default();
            engine::create(&path(&p), &[path(first)], format, &opts).unwrap();
            let before = fs::read(&p).unwrap();
            let result = engine::update(&path(&p), "add", &[path(second)], &opts);
            assert!(
                result.is_err(),
                "{format} folder_first={folder_first} accepted"
            );
            assert_eq!(fs::read(&p).unwrap(), before);
            engine::extract(&path(&p), &path(&tmp.path().join("out")), &opts).unwrap();
        }
    }
}

#[test]
fn add_matches_original_dot_prefix_and_preserves_neighbor() {
    for format in ["zip", "tar"] {
        let tmp = tempfile::tempdir().unwrap();
        let archive = tmp.path().join(format!("daily.{format}"));
        let incoming = tmp.path().join("a.txt");
        fs::write(&incoming, b"new data").unwrap();
        if format == "zip" {
            zip_at(
                &archive,
                &[("./a.txt", b"old"), ("./keep.txt", b"neighbor")],
            );
        } else {
            let mut tar = tar::Builder::new(fs::File::create(&archive).unwrap());
            for (name, contents) in [("./a.txt", "old"), ("./keep.txt", "neighbor")] {
                let mut h = tar::Header::new_gnu();
                h.set_mode(0o644);
                h.set_size(contents.len() as u64);
                h.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
                h.set_cksum();
                tar.append(&h, contents.as_bytes()).unwrap();
            }
            tar.finish().unwrap();
        }
        let opts = EngineOptions::default();
        engine::update(&path(&archive), "add", &[path(&incoming)], &opts).unwrap();
        let entries = engine::list(&path(&archive), &opts).unwrap();
        assert_eq!(entries.len(), 2);
        let dest = tmp.path().join("out");
        engine::extract(&path(&archive), &path(&dest), &opts).unwrap();
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"new data");
        assert_eq!(fs::read(dest.join("keep.txt")).unwrap(), b"neighbor");
    }
}

#[test]
fn root_directory_marker_does_not_block_extraction() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("root.zip");
    zip_at(
        &archive,
        &[
            ("./", b""),
            ("./doc/", b""),
            ("./doc/test.txt", b"data"),
            ("./other", b"skip"),
        ],
    );
    for selected in [vec![], vec!["doc/test.txt".to_string()]] {
        let dest = tmp.path().join(format!("out{}", selected.len()));
        let all = selected.is_empty();
        let opts = EngineOptions {
            selected,
            ..Default::default()
        };
        engine::extract(&path(&archive), &path(&dest), &opts).unwrap();
        assert_eq!(fs::read(dest.join("doc/test.txt")).unwrap(), b"data");
        assert_eq!(dest.join("other").exists(), all);
    }
}

fn gzip_part(data: &[u8]) -> Vec<u8> {
    let mut result = vec![31, 139, 8, 0, 0, 0, 0, 0, 0, 255];
    result.extend(miniz_oxide::deflate::compress_to_vec(data, 6));
    result.extend(crc32fast::hash(data).to_le_bytes());
    result.extend((data.len() as u32).to_le_bytes());
    result
}

#[test]
fn multi_member_gzip_decodes_in_order_and_checks_the_final_member() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("daily.log.gz");
    for (n, tail) in ["February\n", "Feb\n", ""].into_iter().enumerate() {
        let mut source = gzip_part(b"Jan\n");
        source.extend(gzip_part(tail.as_bytes()));
        fs::write(&archive, &source).unwrap();
        let opts = EngineOptions::default();
        let entries = engine::list(&path(&archive), &opts).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(!entries[0].size_known);
        let dest = tmp.path().join(format!("out{n}"));
        engine::extract(&path(&archive), &path(&dest), &opts).unwrap();
        assert_eq!(
            fs::read_to_string(dest.join("daily.log")).unwrap(),
            format!("Jan\n{tail}")
        );
        let crc = source.len() - 8;
        source[crc] ^= 1;
        fs::write(&archive, &source).unwrap();
        let dest = tmp.path().join(format!("invalid{n}"));
        assert!(engine::extract(&path(&archive), &path(&dest), &opts).is_err());
        assert!(!dest.join("daily.log").exists());
    }
}

#[test]
fn empty_explicit_selection_never_expands_to_whole_archive() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("all.zip");
    zip_at(&p, &[("not-selected", b"never")]);
    let dest = tmp.path().join("unwanted");
    let request = Request {
        operation: "extract".into(),
        path: path(&p),
        dest: path(&dest),
        require_selection: true,
        ..Default::default()
    };
    assert!(execute(request).unwrap_err().contains("重新选择"));
    assert!(!dest.exists());
}

#[test]
fn add_merges_dot_directories_preserving_empty_folders_and_comments() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("docs");
    fs::create_dir_all(dir.join("incoming")).unwrap();
    fs::write(dir.join("a.txt"), b"new").unwrap();
    fs::write(dir.join("incoming/record.txt"), b"additional").unwrap();
    let p = tmp.path().join("archive.zip");
    let mut archive = zip::ZipWriter::new(fs::File::create(&p).unwrap());
    archive.set_comment("Project notes").unwrap();
    for name in ["./docs/", "./docs/empty/", "./other/"] {
        archive
            .add_directory(name, SimpleFileOptions::default())
            .unwrap();
    }
    for (name, data) in [
        ("./docs/a.txt", "old"),
        ("./docs/keep.txt", "neighbor"),
        ("other.txt", "other"),
    ] {
        archive
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(data.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
    engine::update(&path(&p), "add", &[path(&dir)], &Default::default()).unwrap();
    let dest = tmp.path().join("out");
    engine::extract(&path(&p), &path(&dest), &Default::default()).unwrap();
    assert_eq!(fs::read(dest.join("docs/a.txt")).unwrap(), b"new");
    assert_eq!(fs::read(dest.join("docs/keep.txt")).unwrap(), b"neighbor");
    assert_eq!(fs::read(dest.join("other.txt")).unwrap(), b"other");
    assert_eq!(
        fs::read(dest.join("docs/incoming/record.txt")).unwrap(),
        b"additional"
    );
    assert!(dest.join("docs/empty").is_dir() && dest.join("other").is_dir());
    let independent = zip::ZipArchive::new(fs::File::open(&p).unwrap()).unwrap();
    assert_eq!(independent.comment(), b"Project notes");
    assert_eq!(
        independent
            .file_names()
            .map(Result::unwrap)
            .filter(|name| name.ends_with("docs/a.txt"))
            .count(),
        1
    );
}

fn listing_revision(p: &Path) -> String {
    execute(Request {
        operation: "list".into(),
        path: path(p),
        capture_revision: true,
        ..Default::default()
    })
    .unwrap()["archive_revision"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap()
        .to_owned()
}

#[test]
fn stale_actions_cannot_touch_sources_or_targets() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("archive.zip");
    let q = tmp.path().join("source.zip");
    let src = tmp.path().join("data.txt");
    fs::write(&src, b"new data").unwrap();
    zip_at(&p, &[("data.txt", b"old")]);
    zip_at(&q, &[("source.txt", b"old")]);
    let version = listing_revision(&p);
    let source = listing_revision(&q);
    zip_at(&p, &[("data.txt", b"new")]);
    zip_at(&q, &[("source.txt", b"new")]);
    let changed = fs::read(&p).unwrap();
    let second = fs::read(&q).unwrap();
    for operation in [
        "rename",
        "delete",
        "comment-set",
        "add",
        "sync",
        "archive-add",
        "archive-move",
        "archive-copy",
        "archive-export",
        "extract",
        "other-source",
    ] {
        let mut request = Request {
            operation: operation.to_owned(),
            path: path(&p),
            inputs: vec![path(&src)],
            name: "notes".to_owned(),
            options: EngineOptions {
                reviewed_archive: Some(version.clone()),
                overwrite: "overwrite".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let out = tmp.path().join("out");
        match operation {
            "rename" => request.inputs = vec!["data.txt".into(), "renamed.txt".into()],
            "delete" => request.inputs = vec!["data.txt".into()],
            "sync" => {
                request.operation = "add".into();
                request.options.update_mode = engine::UpdateMode::Sync;
            }
            "extract" => {
                request.dest = path(&out);
                request.options.selected = vec!["data.txt".into()];
                request.require_selection = true;
            }
            "archive-copy" | "archive-export" | "other-source" => {
                if operation == "archive-export" {
                    request.dest = path(&out);
                    request.path = path(&q);
                }
                if operation == "other-source" {
                    request.operation = "archive-copy".into();
                    request.options.reviewed_archive = Some(listing_revision(&p));
                }
                request.source_archive = Some(engine::archive_export::Source {
                    path: path(&q),
                    selected: vec!["source.txt".into()],
                    ..Default::default()
                });
                request.options.reviewed_source = Some(if operation == "archive-copy" {
                    listing_revision(&q)
                } else {
                    source.clone()
                });
            }
            _ => (),
        }
        let err = execute(request).unwrap_err();
        assert!(err.contains("刷新"), "{operation}: {err}");
        assert_eq!(fs::read(&p).unwrap(), changed, "{operation}");
        assert_eq!(fs::read(&q).unwrap(), second, "{operation}");
        assert_eq!(fs::read(&src).unwrap(), b"new data");
        assert!(!out.exists());
    }
}

#[test]
fn workspace_add_obeys_conflict_choice_for_aliases() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("archive.zip");
    let src = tmp.path().join("data.txt");
    fs::write(&src, b"new").unwrap();
    for mode in ["error", "skip", "rename", "overwrite"] {
        zip_at(&p, &[("./data.txt", b"old")]);
        let before = fs::read(&p).unwrap();
        let result = execute(Request {
            operation: "archive-add".to_owned(),
            path: path(&p),
            inputs: vec![path(&src)],
            options: EngineOptions {
                reviewed_archive: Some(listing_revision(&p)),
                overwrite: mode.into(),
                ..Default::default()
            },
            ..Default::default()
        });
        assert_eq!(result.is_ok(), mode != "error", "{mode}: {result:?}");
        if mode == "error" || mode == "skip" {
            assert_eq!(fs::read(&p).unwrap(), before);
        }
        let dest = tmp.path().join(mode);
        engine::extract(&path(&p), &path(&dest), &Default::default()).unwrap();
        assert_eq!(
            fs::read(dest.join("data.txt")).unwrap(),
            if mode == "overwrite" { b"new" } else { b"old" }
        );
        if mode == "rename" {
            assert_eq!(fs::read(dest.join("data (2).txt")).unwrap(), b"new");
        }
    }
}

// Substitute same-length names in both ZIP headers without setting the
// language flag. This models mixed encoders without relying on a system locale.
fn patch_name(data: &mut [u8], from: &[u8], to: &[u8]) {
    assert_eq!(from.len(), to.len());
    let mut changed = 0;
    for i in 0..=data.len() - from.len() {
        if &data[i..i + from.len()] == from {
            data[i..i + from.len()].copy_from_slice(to);
            changed += 1;
        }
    }
    assert_eq!(changed, 2);
}

#[test]
fn zip_edits_never_reinterpret_a_retained_name_on_default_reopen() {
    for neighbour in ["图片.txt", "keep.txt"] {
        for action in ["delete", "rename", "add"] {
            let tmp = tempfile::tempdir().unwrap();
            let p = tmp.path().join("mixed.zip");
            zip_at(
                &p,
                &[
                    ("ABCD.txt", b"one"),
                    (neighbour, b"two"),
                    ("EF.txt", b"kept"),
                ],
            );
            let mut before = fs::read(&p).unwrap();
            patch_name(&mut before, b"ABCD.txt", b"\xcd\xbc\xc6\xac.txt");
            patch_name(&mut before, b"EF.txt", "é.txt".as_bytes());
            fs::write(&p, &before).unwrap();
            let version = listing_revision(&p);
            let first = execute(Request {
                operation: "list".into(),
                path: path(&p),
                ..Default::default()
            })
            .unwrap();
            assert_eq!(first["entries"][0]["name"], "ͼƬ.txt");
            let input = tmp.path().join("é.txt");
            fs::write(&input, b"new").unwrap();
            let inputs = match action {
                "rename" => vec!["é.txt".into(), "plain.txt".into()],
                "add" => vec![path(&input)],
                _ => vec!["é.txt".into()],
            };
            let result = execute(Request {
                operation: action.into(),
                path: path(&p),
                inputs,
                options: EngineOptions {
                    reviewed_archive: Some(version),
                    ..Default::default()
                },
                ..Default::default()
            });
            if result.is_err() {
                assert_eq!(fs::read(&p).unwrap(), before);
            }
            let after = execute(Request {
                operation: "list".into(),
                path: path(&p),
                ..Default::default()
            })
            .unwrap();
            let names: Vec<_> = after["entries"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["name"].as_str().unwrap())
                .collect();
            assert!(
                names.contains(&"ͼƬ.txt") && names.contains(&neighbour),
                "{action} {result:?} {names:?}"
            );
            if result.is_ok() {
                assert_eq!(names.len(), if action == "delete" { 2 } else { 3 });
                assert_eq!(names.contains(&"é.txt"), action == "add");
                assert_eq!(names.contains(&"plain.txt"), action == "rename");
            }
        }
    }
}

#[test]
fn empty_root_is_unique_and_never_hides_a_payload() {
    for duplicate in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("root.zip");
        if duplicate {
            zip_at(&p, &[("./", b""), ("B/", b""), ("note.txt", b"ok")]);
        } else {
            zip_at(&p, &[("XX", b"hidden"), ("note.txt", b"ok")]);
        }
        let mut data = fs::read(&p).unwrap();
        patch_name(&mut data, if duplicate { b"B/" } else { b"XX" }, b"./");
        fs::write(&p, &data).unwrap();
        for codepage in [None, Some(65001)] {
            let opts = EngineOptions {
                codepage,
                ..Default::default()
            };
            assert!(
                engine::list(&path(&p), &opts).is_err(),
                "duplicate {duplicate} page {codepage:?}"
            );
            let out = tmp.path().join("out");
            assert!(engine::extract(&path(&p), &path(&out), &opts).is_err());
            assert!(!out.join("note.txt").exists());
        }
    }
}

#[test]
fn reviewed_copy_between_directories_in_the_same_zip() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("test.zip");
    zip_at(
        &p,
        &[
            ("orig/", b""),
            ("orig/note.txt", b"abc"),
            ("copy/", b""),
            ("keep", b"k"),
        ],
    );
    let version = listing_revision(&p);
    execute(Request {
        operation: "archive-copy".into(),
        path: path(&p),
        dest: "copy/".into(),
        source_archive: Some(engine::archive_export::Source {
            path: path(&p),
            folder: "orig/".into(),
            selected: vec!["orig/note.txt".into()],
            ..Default::default()
        }),
        options: EngineOptions {
            reviewed_archive: Some(version.clone()),
            reviewed_source: Some(version),
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let out = tmp.path().join("out");
    engine::extract(&path(&p), &path(&out), &Default::default()).unwrap();
    for file in ["orig/note.txt", "copy/note.txt"] {
        assert_eq!(fs::read(out.join(file)).unwrap(), b"abc");
    }
    assert_eq!(fs::read(out.join("keep")).unwrap(), b"k");
}

#[test]
fn reviewed_split_selection_rejects_a_replaced_later_volume() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("test.zip");
    let first = tmp.path().join("test.zip.001");
    let second = tmp.path().join("test.zip.002");
    zip_at(&p, &[("docs/", b""), ("docs/old.txt", b"old")]);
    let mut data = fs::read(&p).unwrap();
    fs::write(&first, &data[..25]).unwrap();
    fs::write(&second, &data[25..]).unwrap();
    let version = listing_revision(&first);
    patch_name(&mut data, b"old.txt", b"new.txt");
    fs::write(&second, &data[25..]).unwrap();
    let out = tmp.path().join("out");
    let extract = |revision: String| {
        execute(Request {
            operation: "extract".into(),
            path: path(&first),
            dest: path(&out),
            require_selection: true,
            options: EngineOptions {
                reviewed_archive: Some(revision),
                selected: vec!["docs/".into()],
                ..Default::default()
            },
            ..Default::default()
        })
    };
    assert!(extract(version).unwrap_err().contains("刷新"));
    assert!(!out.exists());
    extract(listing_revision(&first)).unwrap();
    assert_eq!(fs::read(out.join("docs/new.txt")).unwrap(), b"old");
}

#[test]
fn missing_selected_names_never_partially_publish() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("chosen.zip");
    zip_at(
        &p,
        &[("a.txt", b"a"), ("doc/child.txt", b"b"), ("empty/", b"")],
    );
    let version = listing_revision(&p);
    for smart in [false, true] {
        for (i, names) in [
            ["a.txt", "missing.txt"],
            ["doc/", "gone/"],
            ["doc/", "doc/missing.txt"],
            ["a.txt", "a.txt/"],
            ["doc/", "doc/child.txt"],
            ["a.txt", "empty/"],
        ]
        .into_iter()
        .enumerate()
        {
            let out = tmp.path().join(format!("out-{smart}-{i}"));
            let result = execute(Request {
                operation: "extract".into(),
                path: path(&p),
                dest: path(&out),
                require_selection: true,
                smart,
                options: EngineOptions {
                    reviewed_archive: Some(version.clone()),
                    selected: names.map(str::to_owned).to_vec(),
                    ..Default::default()
                },
                ..Default::default()
            });
            if i < 4 {
                assert!(result.is_err(), "{names:?} {result:?}");
                assert!(!out.exists());
            } else {
                assert_eq!(result.unwrap()["files"], 1);
                assert!(out.is_dir());
            }
        }
    }
}
#[test]
fn validated_zip_root_counts_for_source_retention_checks() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("root.zip");
    zip_at(&p, &[("./", b""), ("./note.txt", b"abc")]);
    for codepage in [None, Some(65001)] {
        let dir = tmp.path().join(format!("out-{codepage:?}"));
        let inventory = std::sync::Arc::new(std::sync::OnceLock::new());
        let options = EngineOptions {
            codepage,
            extraction_inventory: Some(inventory.clone()),
            ..Default::default()
        };
        engine::extract(&path(&p), &path(&dir), &options).unwrap();
        let actual = inventory.get().unwrap();
        assert_eq!((actual.entries, actual.files), (2, 1));
        assert_eq!(fs::read(dir.join("note.txt")).unwrap(), b"abc");
    }
}

#[test]
fn reviewed_zip_rar_and_7z_bind_all_pinned_volumes() {
    use engine::{JobControl, ReviewedInput};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (folder, stem) in [
        ("original-bandizip", "split."),
        ("deep/rar15", "multivol_oldnaming_rar300."),
    ] {
        for source in fs::read_dir(fixtures.join(folder)).unwrap() {
            let source = source.unwrap();
            if source.file_name().to_string_lossy().starts_with(stem) {
                fs::write(
                    root.join(source.file_name()),
                    fs::read(source.path()).unwrap(),
                )
                .unwrap();
            }
        }
    }
    fs::write(root.join("doc.txt"), b"data").unwrap();
    let seven = root.join("whole.7z");
    engine::create(
        &path(&seven),
        &[path(&root.join("doc.txt"))],
        "7z",
        &EngineOptions::default(),
    )
    .unwrap();
    let data = fs::read(&seven).unwrap();
    fs::write(root.join("review.7z.001"), &data[..32]).unwrap();
    fs::write(root.join("review.7z.002"), &data[32..]).unwrap();
    let ctl = JobControl::new();
    assert!(!ReviewedInput::capture(&seven, &ctl).unwrap().is_multi_volume());
    for (entry, other) in [
        ("review.7z.001", "review.7z.002"),
        ("split.zip", "split.z02"),
        ("split.z01", "split.zip"),
        (
            "multivol_oldnaming_rar300.rar",
            "multivol_oldnaming_rar300.r00",
        ),
        (
            "multivol_oldnaming_rar300.r00",
            "multivol_oldnaming_rar300.rar",
        ),
    ] {
        let input = root.join(entry);
        let companion = root.join(other);
        let original = fs::read(&companion).unwrap();
        let version = listing_revision(&input);
        let guard = ReviewedInput::checked(&input, Some(&version), &ctl).unwrap();
        assert!(guard.as_ref().unwrap().is_multi_volume(), "{entry}");
        assert!(
            fs::OpenOptions::new().write(true).open(&companion).is_err(),
            "{entry}"
        );
        drop(guard);
        let mut changed = original.clone();
        let last = changed.len() - 1;
        changed[last] ^= 1;
        fs::write(&companion, &changed).unwrap();
        assert!(
            ReviewedInput::checked(&input, Some(&version), &ctl).is_err(),
            "{entry}"
        );
        fs::write(&companion, &original).unwrap();
    }
}
