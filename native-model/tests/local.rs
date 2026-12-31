//! Only ordinary directories and unnamed files created by these tests.
//! No link, alternate-stream, transaction or special volume operations.
use qing_model::{Column, LocalBrowser, Move, Scope};
use std::fs;

#[test]
fn paging_shares_previous_data_and_a_changed_directory_rejects_old_cursor() {
    let root = tempfile::tempdir().unwrap();
    for i in 0..1006 {
        fs::write(root.path().join(format!("report-{i:04}.txt")), [0]).unwrap();
    }
    let mut view = LocalBrowser::open(root.path().to_str().unwrap()).unwrap();
    assert_eq!(view.len(), 1000);
    assert_eq!(view.loaded(), 1000);
    assert_eq!(view.total(), 1006);
    assert!(view.has_more());
    view.select(998, false, false);
    let mut old = view.clone();
    assert!(view.load_more().unwrap());
    assert!(!view.load_more().unwrap());
    assert_eq!(view.loaded(), view.total());
    assert_eq!(old.loaded(), 1000);
    assert!(std::ptr::eq(old.row(0).unwrap(), view.row(0).unwrap()));
    view.select(1003, false, true);
    assert_eq!(view.selection_len(), 6);
    assert_eq!(old.selection_len(), 1);
    view.search("REPORT-100", Scope::Folder);
    assert_eq!(view.selection_len(), 4);
    assert_eq!(view.len(), 6);
    view.search("", Scope::Folder);
    assert_eq!(view.selection_len(), 6);
    fs::write(root.path().join("another.txt"), b"one").unwrap();
    assert!(old.load_more().is_err());
    assert_eq!(old.loaded(), 1000);
    assert!(old.has_more());
    assert!(view.changed(990).unwrap());
    assert_eq!(view.refresh().unwrap(), 0);
    assert_eq!(view.loaded(), 1007);
    assert_eq!(view.selection_len(), 6);
    assert_eq!(
        view.row(view.cursor().unwrap()).unwrap().name,
        "report-1003.txt"
    );
}

#[test]
fn paging_the_tree_and_an_empty_filter_keeps_independent_cursors() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_str().unwrap();
    for i in 0..1002 {
        fs::create_dir(root.path().join(format!("folder-{i:04}"))).unwrap();
    }
    let mut view = LocalBrowser::open(path).unwrap();
    let mut stale = view.clone();
    let rows = view.tree_len();
    assert!(view.tree_has_more(path));
    assert_eq!(view.loaded(), 1000);
    view.search("folder-1001", Scope::Folder);
    assert_eq!(view.len(), 0);
    assert!(view.tree_load_more(path).unwrap());
    assert!(!view.tree_has_more(path));
    assert_eq!(view.tree_len(), rows + 2);
    assert!(view.has_more());
    assert_eq!(view.len(), 0);
    assert!(view.load_more().unwrap());
    assert_eq!(view.len(), 1);
    assert_eq!(view.row(0).unwrap().name, "folder-1001");
    assert_eq!(view.tree_len(), rows + 2);
    fs::create_dir(root.path().join("another")).unwrap();
    assert!(stale.tree_load_more(path).is_err());
    assert_eq!(stale.tree_len(), rows);
    assert!(stale.tree_has_more(path));
}

#[test]
fn filtered_refresh_rechecks_file_identity_in_both_the_visible_and_saved_selection() {
    let root = tempfile::tempdir().unwrap();
    for name in ["a", "b", "c"] {
        fs::write(root.path().join(name), name).unwrap();
    }
    let mut view = LocalBrowser::open(root.path().to_str().unwrap()).unwrap();
    view.select(0, false, false);
    view.select(1, true, false);
    view.search("c", Scope::Folder);
    assert_eq!(view.selection_len(), 0);
    view.select(0, false, false);
    fs::write(root.path().join("a"), b"changed").unwrap();
    fs::write(root.path().join("000"), b"new").unwrap();
    assert_eq!(view.refresh().unwrap(), 0);
    assert_eq!(view.query(), "c");
    assert_eq!(
        view.selected_paths(),
        [root.path().join("c").to_str().unwrap()]
    );
    assert_eq!(view.cursor(), Some(0));
    view.search("", Scope::Folder);
    assert_eq!(
        view.selected_paths(),
        [root.path().join("b").to_str().unwrap()]
    );
    assert_eq!(view.row(view.cursor().unwrap()).unwrap().name, "b");
}

#[test]
fn probes_and_refresh_invalidate_changed_or_missing_rows_without_reusing_an_old_index() {
    let root = tempfile::tempdir().unwrap();
    let work = root.path().join("work");
    fs::create_dir(&work).unwrap();
    for name in ["a", "b", "c"] {
        fs::write(work.join(name), name).unwrap();
    }
    let mut view = LocalBrowser::open(work.to_str().unwrap()).unwrap();
    assert!(!view.changed(0).unwrap());
    view.select(0, false, false);
    view.select(2, false, true);
    fs::write(work.join("a"), b"changed").unwrap();
    fs::remove_file(work.join("b")).unwrap();
    assert!(view.changed(0).unwrap());
    assert_eq!(view.refresh().unwrap(), 2);
    assert_eq!(view.selection_len(), 1);
    assert_eq!(view.selected_paths(), [work.join("c").to_str().unwrap()]);
    assert_eq!(view.anchor(), None);
    assert_eq!(view.cursor(), Some(1));
    assert!(!view.changed(0).unwrap());
    fs::rename(&work, root.path().join("retained")).unwrap();
    assert!(view.refresh().is_err());
    assert!(view.failed());
    assert!(view.is_empty());
    assert_eq!(view.selection_len(), 0);
    assert_eq!(view.cursor(), None);
    assert!(!view.has_more());
    assert!(view.up().unwrap());
    assert!(!view.failed());
}

#[test]
fn navigation_commits_history_after_success_and_direct_entry_keeps_a_reachable_branch() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("second");
    let leaf = first.join("leaf");
    fs::create_dir_all(&leaf).unwrap();
    fs::create_dir(&second).unwrap();
    fs::write(first.join("text"), b"ok").unwrap();
    let mut view = LocalBrowser::open(root.path().to_str().unwrap()).unwrap();
    assert_eq!(view.tree_len(), 4);
    assert_eq!(view.tree_row(0).unwrap().leaf, "此电脑");
    assert_eq!(view.tree_row(0).unwrap().siblings, 2);
    let at = view.tree_position(first.to_str().unwrap()).unwrap();
    assert_eq!(view.tree_move(at, Move::Right, 5).unwrap(), Some(at));
    assert_eq!(view.tree_move(at, Move::Right, 5).unwrap(), Some(at + 1));
    assert_eq!(view.tree_row(at + 1).unwrap().leaf, "leaf");
    assert_eq!(view.tree_len(), 5);
    assert_eq!(view.tree_move(at, Move::Left, 5).unwrap(), Some(at));
    assert_eq!(view.tree_len(), 4);
    assert!(view.enter(first.to_str().unwrap()).unwrap());
    assert_eq!(view.row(0).unwrap().name, "leaf");
    assert_eq!(view.parent(), root.path().to_str());
    assert!(view.up().unwrap());
    assert_eq!(view.row(view.cursor().unwrap()).unwrap().name, "first");
    assert!(view.back().unwrap());
    assert!(view.can_forward());
    let index = view.history_index();
    assert!(view
        .enter(root.path().join("missing").to_str().unwrap())
        .is_err());
    assert_eq!(view.history_index(), index);
    assert!(view.can_forward());
    assert!(view.enter(second.to_str().unwrap()).unwrap());
    assert!(!view.can_forward());
    assert_eq!(view.history().count(), 3);
    assert!(view.go_to(0).unwrap());
    assert!(!view.back().unwrap());
    assert!(view.forward().unwrap());
    assert_eq!(view.path(), first.to_str().unwrap());
}

#[test]
fn history_restores_both_search_and_ordinary_focus_across_pages_without_selection() {
    use qing_model::{LocalArrival, LocalDestination};
    let root = tempfile::tempdir().unwrap();
    for i in 0..1002 {
        fs::create_dir(root.path().join(format!("item-{i:04}"))).unwrap();
    }
    let first = root.path().to_str().unwrap();
    let child = root.path().join("item-1001");
    let mut view = LocalBrowser::open(first).unwrap();
    view.select(999, false, false);
    view.search("item-1001", Scope::Folder);
    view.load_more().unwrap();
    view.sort(Column::Name, true);
    view.select(0, false, false);
    view.enter(child.to_str().unwrap()).unwrap();
    view.sort(Column::Name, false);

    // The second poll follows the first page. Stop before a continuation
    // and keep the current folder, filter and history untouched.
    let calls = std::cell::Cell::new(0);
    let stopped = view.revisit_while(LocalDestination::Up, || {
        calls.set(calls.get() + 1);
        calls.get() < 2
    });
    assert!(stopped.is_err());
    assert_eq!(calls.get(), 2);
    assert_eq!(view.path(), child.to_str().unwrap());
    assert_eq!(view.history_index(), 1);
    assert!(!view.can_forward());

    assert_eq!(
        view.revisit_while(LocalDestination::Up, || true).unwrap(),
        LocalArrival::Loaded
    );
    assert_eq!(view.path(), first);
    assert_eq!(view.loaded(), 1002);
    assert_eq!(view.query(), "item-1001");
    assert_eq!(view.len(), 1);
    assert!(view.descending());
    assert_eq!(view.cursor(), Some(0));
    assert_eq!(view.selection_len(), 0);
    assert_eq!(view.anchor(), None);
    view.search("", Scope::Folder);
    assert_eq!(view.row(view.cursor().unwrap()).unwrap().name, "item-0999");
    assert_eq!(view.selection_len(), 0);
    assert_eq!(view.anchor(), None);

    // The initial and most recent steps have the same path but different
    // filters. Do not restore a different visit's search or row index.
    assert!(view.back().unwrap());
    assert_eq!(view.path(), child.to_str().unwrap());
    assert!(!view.descending());
    assert!(view.back().unwrap());
    assert_eq!(view.query(), "item-1001");
    assert_eq!(view.loaded(), 1002);
    assert_eq!(view.cursor(), Some(0));
    assert!(view.go_to(2).unwrap());
    assert_eq!(view.query(), "");
    assert_eq!(view.row(view.cursor().unwrap()).unwrap().name, "item-0999");
    assert_eq!(view.selection_len(), 0);

    // New membership invalidates the old revision before reading more.
    view.back().unwrap();
    fs::create_dir(root.path().join("a-new-member")).unwrap();
    assert_eq!(
        view.revisit_while(LocalDestination::Back, || true).unwrap(),
        LocalArrival::FolderChanged
    );
    assert_eq!(view.loaded(), 1000);
    assert_eq!(view.total(), 1003);
    assert!(view.has_more());
    assert_eq!(view.cursor(), None);
    assert!(view.query().is_empty());
    assert_eq!(view.selection_len(), 0);
    assert!(view.forward().unwrap());
    assert_eq!(view.path(), child.to_str().unwrap());
}

#[test]
fn history_rechecks_focused_file_metadata_before_restoring_input() {
    use qing_model::{LocalArrival, LocalDestination};
    let root = tempfile::tempdir().unwrap();
    let child = root.path().join("child");
    let report = root.path().join("report.txt");
    fs::create_dir(&child).unwrap();
    fs::write(&report, b"initial").unwrap();
    let mut view = LocalBrowser::open(root.path().to_str().unwrap()).unwrap();
    view.search("report", Scope::Folder);
    view.select(0, false, false);
    view.enter(child.to_str().unwrap()).unwrap();
    fs::write(&report, b"independent new data").unwrap();
    let arrival = view.revisit_while(LocalDestination::Back, || true).unwrap();
    // Some filesystems also update the parent timestamp on an in-place edit.
    match arrival {
        LocalArrival::FocusChanged => assert_eq!(view.query(), "report"),
        LocalArrival::FolderChanged => assert!(view.query().is_empty()),
        other => panic!("The old file was treated as current: {other:?}"),
    }
    assert_eq!(view.cursor(), None);
    assert_eq!(view.selection_len(), 0);
}

#[test]
fn local_sort_search_and_selection_share_the_archive_controls() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("folder")).unwrap();
    fs::write(root.path().join("data.TXT"), b"large").unwrap();
    fs::write(root.path().join("note.txt"), b"s").unwrap();
    fs::write(root.path().join("other.md"), b"abc").unwrap();
    let mut view = LocalBrowser::open(root.path().to_str().unwrap()).unwrap();
    view.select_mask("*.txt", true);
    assert_eq!(view.selection_len(), 2);
    view.sort(Column::Size, true);
    assert!(view.row(0).unwrap().is_dir);
    assert_eq!(view.row(1).unwrap().name, "data.TXT");
    assert_eq!(view.selected_indices().collect::<Vec<_>>(), [1, 3]);
    view.search("note", Scope::Folder);
    assert_eq!(view.len(), 1);
    assert_eq!(view.selection_len(), 1);
    view.search("", Scope::Folder);
    assert_eq!(view.selection_len(), 2);
    view.select_type(1, false);
    assert_eq!(view.selection_len(), 0);
}

/// Prepare requests only. Do not submit a move, replacement or copy.
#[test]
fn confirmation_rechecks_ordinary_metadata_across_batches_without_writing_outputs() {
    use qing_model::workspace::{prepare_transfer, review_replacements, Endpoint};
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let target = root.path().join("target");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&target).unwrap();
    for n in 0..203 {
        fs::write(source.join(format!("report-{n:03}.txt")), b"source").unwrap();
    }
    let mut left = LocalBrowser::open(source.to_str().unwrap()).unwrap();
    let right = LocalBrowser::open(target.to_str().unwrap()).unwrap();
    left.select_all();
    let reviewed = review_replacements(
        Endpoint::Local(&left),
        Endpoint::Local(&right),
        false,
        || false,
    )
    .unwrap();
    let prepare = |view: &LocalBrowser, moving, policy: &str| {
        prepare_transfer(
            Endpoint::Local(view),
            Endpoint::Local(&right),
            moving,
            policy,
            false,
            (policy == "overwrite").then(|| reviewed.clone()),
            || false,
        )
    };
    let choices = [
        (true, "error"),
        (false, "overwrite"),
        (false, "error"),
        (false, "skip"),
        (false, "rename"),
    ];
    for (moving, policy) in choices {
        assert_eq!(prepare(&left, moving, policy).unwrap().inputs.len(), 203);
    }
    let archive = qing_model::Browser::new(Default::default());
    let add_to_archive = |view: &LocalBrowser| {
        prepare_transfer(
            Endpoint::Local(view),
            Endpoint::Archive {
                browser: &archive,
                path: "memory.zip",
                password: None,
                codepage: None,
                revision: Some("reviewed-version"),
                editable: true,
            },
            false,
            "skip",
            false,
            None,
            || false,
        )
    };
    assert_eq!(add_to_archive(&left).unwrap().operation, "archive-add");
    let checks = std::cell::Cell::new(0usize);
    let stopped = prepare_transfer(
        Endpoint::Local(&left),
        Endpoint::Local(&right),
        true,
        "error",
        false,
        None,
        || {
            checks.set(checks.get() + 1);
            checks.get() >= 3
        },
    );
    assert!(stopped.is_err_and(|reason| reason.contains("取消")));
    assert_eq!(checks.get(), 3);
    let changed = source.join("report-202.txt");
    fs::write(&changed, b"changed while confirmation was open").unwrap();
    for (moving, policy) in choices {
        let Err(error) = prepare(&left, moving, policy) else {
            panic!("accepted a changed source in the second metadata batch")
        };
        assert!(error.contains("来源") && error.contains("未执行操作"));
    }
    assert!(add_to_archive(&left)
        .is_err_and(|error| error.contains("来源") && error.contains("未执行操作")));
    assert_eq!(left.refresh().unwrap(), 1);
    fs::write(target.join("new.txt"), b"existing").unwrap();
    let Err(error) = prepare(&left, false, "overwrite") else {
        panic!("accepted a changed destination")
    };
    assert!(error.contains("目标") && error.contains("未执行操作"));
    assert_eq!(fs::read_dir(&source).unwrap().count(), 203);
    assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    assert_eq!(fs::read(target.join("new.txt")).unwrap(), b"existing");
    assert_eq!(
        fs::read(changed).unwrap(),
        b"changed while confirmation was open"
    );
}
