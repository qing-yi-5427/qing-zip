#![cfg(all(windows, target_pointer_width = "64"))]
//! Ordinary ZIPs in a fresh directory. No external applications or Shell actions.
use qzip_core::engine::{
    deep_extract::{Session, Settings},
    JobControl,
};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Write},
    path::Path,
};

fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        out.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn session(root: &Path, paths: &[&Path], archives: usize) -> Session {
    Session::start(
        paths.iter().map(|p| p.display().to_string()).collect(),
        root.join("output").to_str().unwrap(),
        true,
        Default::default(),
        Settings {
            archives,
            recovery_directory: Some(root.join("recovery").display().to_string()),
            ..Default::default()
        },
    )
    .unwrap()
}

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut paths = vec![dir.to_owned()];
    while let Some(base) = paths.pop() {
        for entry in fs::read_dir(base).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                paths.push(entry.path());
            } else {
                assert!(kind.is_file());
                let name = entry.file_name().into_string().unwrap();
                assert!(found
                    .insert(name, fs::read(entry.path()).unwrap())
                    .is_none());
            }
        }
    }
    found
}

fn expand_in_steps(steps: &[usize]) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = root.join("set.zip");
    let contents: Vec<_> = (0..4)
        .map(|i| archive(&[(&format!("payload{i}.txt"), &[i])]))
        .collect();
    let original = archive(&[
        ("part0.zip", &contents[0]),
        ("part1.zip", &contents[1]),
        ("part2.zip", &contents[2]),
        ("part3.zip", &contents[3]),
    ]);
    fs::write(&source, &original).unwrap();
    let mut job = session(root, &[&source], 1);
    let mut report = job.drive(&JobControl::new()).unwrap();
    let decoded = report.decoded_bytes;
    let mut deferred_counts = Vec::new();
    for (round, &limit) in steps.iter().enumerate() {
        assert!(report.partial && !report.finished);
        assert_eq!(report.pending.len(), 1);
        assert!(report.pending[0].reason.contains("压缩包数量"));
        assert!(report.outputs.is_empty() && !root.join("output").exists());
        assert_eq!(fs::read(&source).unwrap(), original);
        deferred_counts.push(report.undiscovered_sources);
        assert_eq!(report.decoded_files, 4 + round as u64);
        assert_eq!(report.archives, 2 + round);
        let node = report.pending[0].node;
        assert!(job.resume(node, false, None, None).is_err());
        let settings = Settings {
            archives: limit,
            ..Default::default()
        };
        job.resume(node, false, None, Some(settings)).unwrap();
        report = job.drive(&JobControl::new()).unwrap();
    }
    assert!(
        report.finished && !report.partial,
        "{} {:?}",
        report.summary,
        files(&root.join("output")).keys()
    );
    assert_eq!(
        deferred_counts,
        (0..steps.len()).map(|n| 3 - n as u64).collect::<Vec<_>>()
    );
    assert_eq!((report.archives, report.undiscovered_sources), (5, 0));
    assert_eq!(
        (report.decoded_files, report.decoded_bytes),
        (8, decoded + 4)
    );
    assert_eq!(
        files(&root.join("output")),
        (0..4)
            .map(|i| (format!("payload{i}.txt"), vec![i]))
            .collect()
    );
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn raising_the_limit_scans_all_remaining_children_once() {
    expand_in_steps(&[8]);
}

#[test]
fn raising_one_slot_at_a_time_resumes_the_same_verified_tree() {
    expand_in_steps(&[2, 3, 5]);
}

#[test]
fn skipping_the_overflow_preserves_each_unscanned_file() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = root.join("set.zip");
    let child = archive(&[("leaf.txt", b"inside")]);
    let original = archive(&[
        ("one.zip", &child),
        ("two.zip", &child),
        ("note.txt", b"keep me"),
    ]);
    fs::write(&source, &original).unwrap();
    let mut job = session(root, &[&source], 1);
    let first = job.drive(&JobControl::new()).unwrap();
    assert_eq!(first.pending.len(), 1);
    job.resume(first.pending[0].node, true, None, None).unwrap();
    let last = job.drive(&JobControl::new()).unwrap();
    assert!(last.finished && last.partial);
    assert!(last.pending.is_empty());
    assert_eq!(last.undiscovered_sources, 2);
    assert_eq!(last.decoded_bytes, first.decoded_bytes);
    assert!(last.summary.contains("2 个文件"));
    assert_eq!(
        files(&root.join("output")),
        BTreeMap::from([
            ("one.zip".into(), child.clone()),
            ("two.zip".into(), child),
            ("note.txt".into(), b"keep me".to_vec()),
        ])
    );
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn two_roots_resume_without_publishing_or_charging_either_tail_early() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let first = root.join("first.zip");
    let second = root.join("second.zip");
    let a = archive(&[("first.txt", b"a")]);
    let b = archive(&[("second.txt", b"b")]);
    let zipped_a = archive(&[("a.zip", &a)]);
    let zipped_b = archive(&[("b.zip", &b)]);
    fs::write(&first, &zipped_a).unwrap();
    fs::write(&second, &zipped_b).unwrap();
    let mut job = session(root, &[&first, &second], 2);
    let paused = job.drive(&JobControl::new()).unwrap();
    assert_eq!(paused.pending.len(), 1);
    assert_eq!(paused.undiscovered_sources, 1);
    assert!(paused.outputs.is_empty() && !root.join("output").exists());
    job.resume(
        paused.pending[0].node,
        false,
        None,
        Some(Settings {
            archives: 4,
            ..Default::default()
        }),
    )
    .unwrap();
    let result = job.drive(&JobControl::new()).unwrap();
    assert!(result.finished && !result.partial, "{}", result.summary);
    assert_eq!(result.decoded_files, 4);
    assert_eq!(result.decoded_bytes, (a.len() + b.len() + 2) as u64);
    assert_eq!(
        files(&root.join("output")),
        BTreeMap::from([
            ("first.txt".into(), b"a".to_vec()),
            ("second.txt".into(), b"b".to_vec()),
        ])
    );
    assert_eq!(fs::read(&first).unwrap(), zipped_a);
    assert_eq!(fs::read(&second).unwrap(), zipped_b);
}

#[test]
fn deferred_companion_is_never_collapsed_into_an_inferred_volume() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = root.join("ordinary.zip");
    let child = archive(&[("member.txt", b"child")]);
    let original = archive(&[("group.001", &child), ("group.002", b"unrelated text")]);
    fs::write(&source, &original).unwrap();
    let mut job = session(root, &[&source], 1);
    let paused = job.drive(&JobControl::new()).unwrap();
    assert_eq!(paused.pending.len(), 1);
    assert_eq!(paused.undiscovered_sources, 1);
    job.resume(
        paused.pending[0].node,
        false,
        None,
        Some(Settings {
            archives: 2,
            ..Default::default()
        }),
    )
    .unwrap();
    let report = job.drive(&JobControl::new()).unwrap();
    assert!(report.finished && !report.partial, "{}", report.summary);
    assert_eq!(report.retained_matching_files.len(), 1);
    assert!(report.retained_matching_files[0].ends_with("group.002"));
    assert_eq!(
        files(&root.join("output")),
        BTreeMap::from([
            ("member.txt".into(), b"child".to_vec()),
            ("group.002".into(), b"unrelated text".to_vec()),
        ])
    );
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn resumed_discovery_is_covered_by_the_recovery_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = root.join("example.zip");
    let child = archive(&[("test.txt", b"before")]);
    let original = archive(&[("a.zip", &child), ("b.zip", &child)]);
    fs::write(&source, &original).unwrap();
    let mut job = session(root, &[&source], 1);
    let report = job.drive(&JobControl::new()).unwrap();
    assert_eq!(report.undiscovered_sources, 1);
    job.record_recovery(false).unwrap();
    job.verify_recovery().unwrap();
    let stage = job.recovery_location().unwrap();
    let mut folders = fs::read_dir(stage).unwrap().filter_map(|e| {
        let e = e.unwrap();
        e.file_type().unwrap().is_dir().then(|| e.path())
    });
    let tail = folders.next().unwrap().join("b.zip");
    assert!(folders.next().is_none());
    assert_eq!(fs::read(&tail).unwrap(), child);
    fs::write(&tail, b"changed own test copy").unwrap();
    assert!(job
        .verify_recovery()
        .unwrap_err()
        .contains("恢复文件已变化"));
    assert!(!root.join("output").exists());
    assert_eq!(fs::read(&source).unwrap(), original);
}
