//! Two-pane replacement preparation only. All files are private temporary
//! ordinary files. No request is submitted and no output is published.
use qzip_core::engine::file_workspace::ReviewedTargets;
use qing_model::{
    workspace::{prepare_transfer, review_replacements, Endpoint},
    Browser, Column, Entry, LocalBrowser, Scope,
};
use std::{fs, path::Path, sync::Arc};

fn open(path: &Path) -> LocalBrowser {
    LocalBrowser::open(path.to_str().unwrap()).unwrap()
}

fn review(source: Endpoint<'_>, target: &LocalBrowser) -> Arc<ReviewedTargets> {
    review_replacements(source, Endpoint::Local(target), false, || false).unwrap()
}

fn confirm(
    source: Endpoint<'_>,
    target: &LocalBrowser,
    approved: &Arc<ReviewedTargets>,
) -> Result<qzip_core::operations::Request, String> {
    prepare_transfer(
        source,
        Endpoint::Local(target),
        false,
        "overwrite",
        false,
        Some(approved.clone()),
        || false,
    )
}

fn assert_stale(result: Result<qzip_core::operations::Request, String>) {
    let Err(reason) = result else {
        panic!("stale overwrite approval accepted")
    };
    assert!(
        reason.contains("目标") && reason.contains("未执行操作"),
        "{reason}"
    );
}

#[test]
fn hidden_loaded_file_is_checked_both_before_and_after_confirmation() {
    let left = tempfile::tempdir().unwrap();
    let right = tempfile::tempdir().unwrap();
    let original = left.path().join("报告.txt");
    let old = right.path().join("报告.txt");
    fs::write(&original, b"source").unwrap();
    fs::write(&old, b"old").unwrap();
    fs::write(right.path().join("visible.txt"), b"separate").unwrap();
    let mut source = open(left.path());
    source.select_all();
    let source = Endpoint::Local(&source);
    let mut target = open(right.path());
    target.sort(Column::Size, true);
    target.search("visible", Scope::Folder);
    assert_eq!((target.len(), target.loaded()), (1, 2));
    let approved = review(source, &target);
    assert_eq!((approved.replacements(), approved.merges()), (1, 0));
    let request = confirm(source, &target, &approved).unwrap();
    assert!(Arc::ptr_eq(
        request.options.reviewed_workspace.as_ref().unwrap(),
        &approved
    ));
    // A review is process-local. It cannot become a user setting or CLI value.
    let encoded = serde_json::to_value(&request).unwrap();
    assert!(encoded["options"].get("reviewed_workspace").is_none());
    fs::write(&old, b"edited by another application").unwrap();
    assert_stale(confirm(source, &target, &approved));
    assert!(review_replacements(source, Endpoint::Local(&target), false, || false).is_err());
    assert_eq!(fs::read(&old).unwrap(), b"edited by another application");
    assert_eq!(fs::read(&original).unwrap(), b"source");
}

#[test]
fn same_name_beyond_the_loaded_page_is_reviewed_without_loading_more() {
    let left = tempfile::tempdir().unwrap();
    let right = tempfile::tempdir().unwrap();
    for i in 0..1000 {
        fs::write(right.path().join(format!("a-{i:04}.txt")), []).unwrap();
    }
    let old = right.path().join("z-last.txt");
    fs::write(&old, b"existing").unwrap();
    fs::write(left.path().join("z-last.txt"), b"source").unwrap();
    let mut source = open(left.path());
    source.select_all();
    let source = Endpoint::Local(&source);
    let target = open(right.path());
    assert!(target.has_more());
    assert_eq!(target.loaded(), 1000);
    let approved = review(source, &target);
    assert_eq!(approved.replacements(), 1);
    assert!(confirm(source, &target, &approved).is_ok());
    fs::write(&old, b"new contents on the second page").unwrap();
    assert_stale(confirm(source, &target, &approved));
    assert_eq!(target.loaded(), 1000);
    assert_eq!(fs::read(&old).unwrap(), b"new contents on the second page");
}

#[test]
fn directory_merge_rechecks_nested_files_and_ignores_unselected_content() {
    let left = tempfile::tempdir().unwrap();
    let right = tempfile::tempdir().unwrap();
    for root in [left.path(), right.path()] {
        fs::create_dir_all(root.join("folder/sub")).unwrap();
        fs::write(root.join("folder/sub/report.txt"), b"old").unwrap();
    }
    let unrelated = right.path().join("folder/sub/unrelated.txt");
    fs::write(&unrelated, b"untouched").unwrap();
    let mut source = open(left.path());
    source.select_all();
    let source = Endpoint::Local(&source);
    let target = open(right.path());
    let approved = review(source, &target);
    assert_eq!((approved.replacements(), approved.merges()), (1, 2));
    assert!(confirm(source, &target, &approved).is_ok());
    let old = right.path().join("folder/sub/report.txt");
    fs::write(&old, b"nested edit").unwrap();
    assert_stale(confirm(source, &target, &approved));
    assert_eq!(fs::read(&old).unwrap(), b"nested edit");
    assert_eq!(fs::read(unrelated).unwrap(), b"untouched");
}

#[test]
fn empty_review_cannot_authorize_late_files_or_change_of_policy() {
    let left = tempfile::tempdir().unwrap();
    let right = tempfile::tempdir().unwrap();
    fs::write(left.path().join("next"), b"source").unwrap();
    let mut source = open(left.path());
    source.select_all();
    let source = Endpoint::Local(&source);
    let target = open(right.path());
    let approved = review(source, &target);
    assert_eq!(approved.replacements(), 0);
    let request = confirm(source, &target, &approved).unwrap();
    assert!(request.options.reviewed_workspace.is_some());
    for (policy, review) in [("overwrite", None), ("skip", Some(approved.clone()))] {
        assert!(prepare_transfer(
            source,
            Endpoint::Local(&target),
            false,
            policy,
            false,
            review,
            || false
        )
        .is_err());
    }
    let stopped = review_replacements(source, Endpoint::Local(&target), false, || true);
    assert!(stopped.is_err_and(|s| s.contains("取消")));
    fs::write(right.path().join("next"), b"late arrival").unwrap();
    assert_stale(confirm(source, &target, &approved));
    assert_eq!(
        fs::read(right.path().join("next")).unwrap(),
        b"late arrival"
    );
}

#[test]
fn archive_export_projects_only_selected_roots_and_their_implicit_subfolders() {
    let entries = ["outside/name", r"folder\sub\nested\report", "folder/other"]
        .into_iter()
        .map(|name| Entry {
            name: name.into(),
            is_dir: false,
            size_known: true,
            size: 1,
            packed_size: 1,
            crc: String::new(),
            encrypted: false,
            modified: String::new(),
            created: String::new(),
            accessed: String::new(),
            method: String::new(),
            comment: String::new(),
            attributes: String::new(),
        })
        .collect();
    let mut browser = Browser::new(Arc::new(entries));
    assert!(browser.enter("folder/"));
    let row = browser.position("folder/sub/").unwrap();
    browser.select(row, false, false);
    assert_eq!(browser.selection_len(), 1);
    let source = Endpoint::Archive {
        browser: &browser,
        path: "synthetic.zip",
        password: None,
        codepage: None,
        revision: Some("synthetic"),
        editable: false,
    };
    let right = tempfile::tempdir().unwrap();
    fs::create_dir_all(right.path().join("sub/nested")).unwrap();
    let old = right.path().join("sub/nested/report");
    fs::write(&old, b"old").unwrap();
    fs::write(right.path().join("other"), b"not selected").unwrap();
    let target = open(right.path());
    let approved = review(source, &target);
    assert_eq!((approved.replacements(), approved.merges()), (1, 2));
    let request = confirm(source, &target, &approved).unwrap();
    assert_eq!(request.operation, "archive-export");
    assert_eq!(
        request.options.reviewed_source.as_deref(),
        Some("synthetic")
    );
    assert!(Arc::ptr_eq(
        request.options.reviewed_workspace.as_ref().unwrap(),
        &approved
    ));
    fs::write(&old, b"other application").unwrap();
    assert_stale(confirm(source, &target, &approved));
    assert_eq!(fs::read(&old).unwrap(), b"other application");
    assert_eq!(
        fs::read(right.path().join("other")).unwrap(),
        b"not selected"
    );
}
