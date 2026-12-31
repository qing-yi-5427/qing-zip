use super::*;
pub(super) fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = take_pending_archives();
    let _ = take_pending_folders();
    let _ = take_pending_shell_extractions();
    let _ = take_pending_compression_files();
    let _ = take_pending_partial_compressions();
    let _ = take_pending_launch_issues();
    guard
}
fn paths(args: impl IntoIterator<Item = String>, cwd: &Path, folders: bool) -> Vec<String> {
    let args = args.into_iter().skip(1).collect::<Vec<_>>();
    collect(
        &args,
        cwd,
        if folders {
            StartupMode::CompressFolders
        } else {
            StartupMode::Open
        },
    )
    .0
}
#[test]
fn extraction_switches_do_not_open_tabs_or_compress_folders() {
    for (arg, expected) in [
        ("--smart-extract", StartupMode::SmartExtract),
        ("--extract-here", StartupMode::ExtractHere),
        ("--compress-folder", StartupMode::CompressFolders),
    ] {
        assert_eq!(
            startup_mode(&["app.exe".into(), arg.into(), "a.zip".into()]),
            expected
        );
    }
    assert_eq!(
        startup_mode(&["app.exe".into(), "a.zip".into()]),
        StartupMode::Open
    );
}
#[test]
fn excess_shell_selections_are_atomic() {
    let mut queued = vec![0];
    assert!(extend_group(&mut queued, (0..128).collect()));
    assert_eq!(queued.len(), 128);
    assert!(!extend_group(&mut queued, vec![128]));
    let mut one = vec![0];
    assert!(!extend_group(&mut one, (1..129).collect()));
    assert_eq!(one, [0]);
    assert_eq!(
        startup_mode(&["app.exe".into(), "--selection-limit".into()]),
        StartupMode::LimitNotice
    );
}
#[test]
fn shell_extraction_queue_keeps_the_first_original_until_keep_overrides_it() {
    let _guard = serial();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("queued.zip");
    let capture = |mode| {
        let mut requests = extraction_requests(vec![path.display().to_string()], mode);
        assert_eq!(requests.len(), 1);
        requests.pop().unwrap()
    };
    std::fs::write(&path, b"first").unwrap();
    let first = capture(StartupMode::QuickExtract);
    assert!(first.reviewed.is_some());
    let keep = capture(StartupMode::QuickExtractKeep);
    assert!(keep.reviewed.is_none() && keep.queued_revision.is_some());
    assert_eq!(keep.queued_revision, first.queued_revision);
    assert!(serde_json::to_value(&keep)
        .unwrap()
        .get("queued_revision")
        .is_none());
    assert!(serde_json::to_value(&first)
        .unwrap()
        .get("reviewed")
        .is_none());
    std::fs::rename(&path, root.path().join("original.zip")).unwrap();
    std::fs::write(&path, b"first").unwrap();
    let replacement = capture(StartupMode::QuickExtract);
    assert_ne!(first.reviewed, replacement.reviewed);
    assert_ne!(keep.queued_revision, replacement.queued_revision);
    let mut queue = std::collections::VecDeque::from([first.clone()]);
    queue_extractions(&mut queue, [replacement.clone()]);
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].reviewed, first.reviewed);
    queue_extractions(
        &mut queue,
        [capture(StartupMode::QuickExtractKeep), replacement],
    );
    assert_eq!(queue.len(), 1);
    assert!(queue[0].keep_initial && queue[0].reviewed.is_none());
    assert_eq!(queue[0].queued_revision, first.queued_revision);
    assert_eq!(std::fs::read(&path).unwrap(), b"first");
}

#[test]
fn shell_extraction_queue_retains_mode_destination_and_deduplicates() {
    let _guard = serial();
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("archive.zip");
    std::fs::write(&file, b"data").unwrap();
    let _ = take_pending_shell_extractions();
    for switch in [
        "--smart-extract",
        "--smart-extract",
        "--extract-here",
        "--quick-extract",
        "--quick-extract-keep",
    ] {
        queue_arguments(
            ["app.exe", switch, "archive.zip", "missing.zip", "."]
                .map(str::to_string)
                .to_vec(),
            root.path(),
        );
    }
    let pending = take_pending_shell_extractions();
    assert_eq!(pending.len(), 4);
    assert!(pending[0].smart);
    assert!(!pending[1].smart);
    assert!(!pending[0].quick && pending[0].keep_initial);
    assert!(pending[2].quick && !pending[2].keep_initial);
    assert!(pending[3].quick && pending[3].keep_initial);
    assert_eq!(
        pending[0].path,
        canonical_archive_path(file.to_string_lossy().into_owned()).unwrap()
    );
    assert_eq!(
        Path::new(&pending[0].path).parent().unwrap(),
        Path::new(&pending[0].dest)
    );
    assert!(take_pending_shell_extractions().is_empty());
    assert!(take_pending_folders().is_empty());
}
#[test]
fn extraction_requests_reject_directories_and_missing_paths() {
    let _guard = serial();
    let root = tempfile::tempdir().unwrap();
    assert!(extraction_requests(
        vec![
            root.path().display().to_string(),
            root.path().join("missing.zip").display().to_string()
        ],
        StartupMode::QuickExtract
    )
    .is_empty());
}
#[test]
fn mixed_compression_preserves_both_orders_and_rejects_incomplete_groups() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("相册 1");
    let file = temp.path().join("说明.txt");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(&file, b"readme").unwrap();
    let mut names = vec!["相册 1".to_string(), "说明.txt".to_string()];
    let mut expected = vec![
        canonical_spelling(&dir, true).unwrap(),
        canonical_spelling(&file, false).unwrap(),
    ];
    for _ in 0..2 {
        assert_eq!(compression_files(&names, temp.path()).unwrap(), expected);
        names.reverse();
        expected.reverse();
    }
    names.push("missing".into());
    assert!(compression_files(&names, temp.path()).is_err());
    assert!(canonical_archive_path(dir.display().to_string()).is_err());
}
#[test]
fn compression_arguments_accept_folders_only() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("中文 folder")).unwrap();
    std::fs::write(root.path().join("file.zip"), b"data").unwrap();
    let found = paths(
        [
            "app.exe",
            "--compress-folder",
            "中文 folder",
            "file.zip",
            "missing",
        ]
        .map(str::to_string),
        root.path(),
        true,
    );
    assert_eq!(found.len(), 1);
    assert!(found[0].ends_with("中文 folder"));
}
#[test]
fn file_compression_requests_keep_each_selection_together() {
    let _guard = serial();
    let temp = tempfile::tempdir().unwrap();
    for name in ["one.txt", "文件 二.txt"] {
        std::fs::write(temp.path().join(name), b"x").unwrap();
    }
    let submit = |items: &[&str]| {
        let args = ["qing-zip.exe", "--compress-files"]
            .into_iter()
            .chain(items.iter().copied())
            .map(str::to_string)
            .collect();
        queue_arguments(args, temp.path());
    };
    submit(&["one.txt", "文件 二.txt", "one.txt"]);
    submit(&["one.txt", "missing.txt"]);
    submit(&["文件 二.txt"]);
    let groups = take_pending_compression_files();
    assert_eq!(groups.len(), 2);
    let drafts = take_pending_partial_compressions();
    assert_eq!(drafts.len(), 1);
    assert!(drafts[0].reason.contains("missing.txt"));
    assert!(take_pending_partial_compressions().is_empty());
    let expected: Vec<_> = ["one.txt", "文件 二.txt"]
        .iter()
        .map(|name| canonical_archive_path(temp.path().join(name).display().to_string()).unwrap())
        .collect();
    assert_eq!(groups[0].as_ref().unwrap(), &expected);
    assert_eq!(drafts[0].inputs, &expected[..1]);
    assert_eq!(groups[1].as_ref().unwrap(), &expected[1..]);
    assert!(take_pending_compression_files().is_empty());
    assert!(compression_files(&vec!["one.txt".into(); 129], temp.path()).is_err());
}
#[test]
fn arguments_only_select_existing_regular_files() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("a.zip"), b"test").unwrap();
    let result = paths(
        [
            "app.exe",
            "a.zip",
            "A.zip",
            "--help",
            "https://example.invalid/x.zip",
            "missing.zip",
            ".",
        ]
        .map(str::to_string),
        root.path(),
        false,
    );
    assert_eq!(result.len(), 1);
    assert!(result[0].ends_with("a.zip"));
}
#[test]
fn shell_paths_do_not_resolve_through_a_junction() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("real");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("sample.zip"), b"x").unwrap();
    let link = root.path().join("link");
    let made = std::process::Command::new("cmd.exe")
        .args(["/D", "/C", "mklink", "/J"])
        .arg(&link)
        .arg(&target)
        .output()
        .unwrap();
    assert!(made.status.success());
    assert!(canonical_spelling(&link, true).is_err());
    assert!(canonical_archive_path(link.join("sample.zip").display().to_string()).is_err());
    assert!(paths(
        ["app", "link/sample.zip"].map(str::to_owned),
        root.path(),
        false
    )
    .is_empty());
}
#[test]
fn separate_case_sensitive_archives_survive_argument_collection() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    let enabled = std::process::Command::new("fsutil")
        .args(["file", "setCaseSensitiveInfo"])
        .arg(path)
        .arg("enable")
        .output()
        .unwrap();
    if !enabled.status.success() {
        return;
    } // Host volume does not support per-directory case sensitivity.
    std::fs::write(path.join("Pack.zip"), b"upper").unwrap();
    std::fs::File::create_new(path.join("pack.zip")).unwrap();
    let found = paths(
        ["app", "Pack.zip", "pack.zip", "Pack.zip"].map(str::to_owned),
        path,
        false,
    );
    assert_eq!(found.len(), 2);
    let requests = extraction_requests(found, StartupMode::ExtractHere);
    assert_eq!(requests.len(), 2);
    assert_ne!(requests[0].path, requests[1].path);
}
#[test]
fn pending_arguments_survive_until_drained_once() {
    let _guard = serial();
    let _ = take_pending_archives();
    enqueue_from(vec!["C:\\one.zip".into()], Origin::Startup);
    enqueue_from(
        vec!["C:\\one.zip".into(), "C:\\two.7z".into()],
        Origin::Forwarded,
    );
    assert_eq!(take_pending_archives().len(), 2);
    assert!(take_pending_archives().is_empty());
}
#[test]
fn canonical_paths_normalize_aliases_but_reject_nonfiles() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("sample.zip");
    std::fs::write(&file, b"test").unwrap();
    let alias = root.path().join(".").join("sample.zip");
    assert_eq!(
        canonical_archive_path(file.to_string_lossy().into_owned()).unwrap(),
        canonical_archive_path(alias.to_string_lossy().into_owned()).unwrap()
    );
    assert!(canonical_archive_path(root.path().to_string_lossy().into_owned()).is_err());
    assert!(canonical_archive_path("https://example.invalid/archive.zip".into()).is_err());
}

#[test]
fn invalid_launch_items_report_their_positions_without_hiding_valid_files() {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    let _guard = serial();
    let root = tempfile::tempdir().unwrap();
    let file = "文档 甲.zip";
    std::fs::write(root.path().join(file), b"archive").unwrap();
    let args = launch_args(
        [
            OsString::from("app.exe"),
            "缺失.zip".into(),
            file.into(),
            OsString::from_wide(&[0xd800]),
            "https://invalid.example/private".into(),
            "ignored\nline".into(),
            file.into(),
        ]
        .into_iter(),
    );
    let chosen = queue_arguments(args, root.path()).unwrap();
    assert!(chosen.ends_with(file));
    assert_eq!(take_pending_archives(), [chosen]);
    let problem = take_pending_launch_issues().unwrap();
    assert!(problem.contains("4 项"));
    assert!(problem.contains("第 1 项「缺失.zip」"));
    assert!(problem.contains("第 3 项"));
    assert!(problem.contains("来源不存在"));
    assert!(problem.contains("另有 1 项"));
    assert!(!problem.contains("invalid.example"));
    assert!(!problem.contains("private"));
    assert!(take_pending_launch_issues().is_none());
}

#[test]
fn mixed_shell_actions_report_their_own_source_and_keep_valid_members() {
    let _guard = serial();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("档案.zip"), b"archive").unwrap();
    std::fs::create_dir(root.path().join("文件夹")).unwrap();
    let submit = |switch: &str| {
        queue_arguments(
            ["app.exe", switch, "档案.zip", "文件夹", "已移动.zip"]
                .map(str::to_owned)
                .to_vec(),
            root.path(),
        )
    };
    submit("--compress-folder");
    let folders = take_pending_folders();
    assert_eq!(folders.len(), 1);
    assert!(folders[0].ends_with("文件夹"));
    let msg = take_pending_launch_issues().unwrap();
    assert!(msg.contains("档案.zip") && msg.contains("已移动.zip"));
    for (action, verb) in [
        ("--smart-extract", "智能解压"),
        ("--extract-here", "解压到当前目录"),
        ("--quick-extract-keep", "一键解压"),
    ] {
        submit(action);
        let group = take_pending_shell_extractions();
        assert_eq!(group.len(), 1);
        assert!(group[0].path.ends_with("档案.zip"));
        assert!(group[0].keep_initial);
        let msg = take_pending_launch_issues().unwrap();
        assert!(msg.contains(verb) && msg.contains("2 项"));
        assert!(msg.contains("文件夹") && msg.contains("已移动.zip"));
    }
    submit("--compress-files");
    assert!(take_pending_compression_files().is_empty());
    assert!(take_pending_launch_issues().is_none());
    let drafts = take_pending_partial_compressions();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].inputs.len(), 2);
    assert!(drafts[0].reason.contains("已移动.zip"));
    queue_arguments(
        ["app.exe", "--compress-files", "已移动.zip"]
            .map(str::to_owned)
            .to_vec(),
        root.path(),
    );
    assert!(take_pending_partial_compressions().is_empty());
    assert!(take_pending_compression_files()[0]
        .as_ref()
        .unwrap_err()
        .contains("已移动.zip"));
    assert!(take_pending_launch_issues().is_none());
}

#[test]
fn over_limit_launch_preserves_prior_work_and_never_opens_a_prefix() {
    let _guard = serial();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("档案.zip"), b"archive").unwrap();
    for switch in [
        "--compress-files",
        "--compress-folder",
        "--extract-here",
        "--selection-limit",
    ] {
        let mut args = vec!["app.exe".into(), switch.into()];
        if switch != "--selection-limit" {
            args.extend(vec!["档案.zip".to_owned(); SHELL_LIMIT + 1]);
        }
        let verb = startup_mode(&args);
        assert_eq!(
            rejected_compression(verb, args.len() - 2),
            switch != "--extract-here"
        );
        assert_eq!(
            rejected_compression(verb, SHELL_LIMIT),
            switch == "--selection-limit"
        );
        queue_arguments(args, root.path());
        let issue = take_pending_launch_issues().unwrap();
        assert!(issue.contains("128"));
        assert_eq!(issue.contains("新建压缩包"), switch != "--extract-here");
        assert!(take_pending_compression_files().is_empty());
        assert!(take_pending_partial_compressions().is_empty());
        assert!(take_pending_shell_extractions().is_empty());
        assert!(take_pending_folders().is_empty());
    }
    let pending = (0..OPEN_LIMIT)
        .map(|i| format!("pending {i}"))
        .collect::<Vec<_>>();
    assert!(enqueue_from(pending.clone(), Origin::Startup));
    queue_arguments(vec!["app.exe".into(), "档案.zip".into()], root.path());
    assert!(take_pending_launch_issues().unwrap().contains("已满"));
    assert_eq!(take_pending_archives(), pending);
    for _ in 0..7 {
        queue_arguments(
            vec!["app.exe".into(), "--compress-folder".into()],
            root.path(),
        );
    }
    let summary = take_pending_launch_issues().unwrap();
    assert!(summary.contains("另有 3 次"));
    assert!(take_pending_launch_issues().is_none());
}
