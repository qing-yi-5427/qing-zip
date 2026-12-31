//! Pure request construction and receipt presentation. Do not submit any of
//! the generated requests to the engine or interact with Windows links/ADS.
use qzip_core::engine::file_workspace::{LinkKind, LinkReceipt, StreamInfo, StreamInventory};
use qing_model::{workspace::*, Browser, Entry, LocalBrowser, Scope};
use serde_json::json;
use std::sync::Arc;

fn archive() -> Browser {
    let mut view = Browser::new(Arc::new(
        [r"folder\a.txt", "folder/sub/inner.txt", "other/data"]
            .into_iter()
            .map(|name| Entry {
                name: name.into(),
                size: 4,
                packed_size: 4,
                size_known: true,
                is_dir: false,
                crc: String::new(),
                encrypted: false,
                modified: String::new(),
                created: String::new(),
                accessed: String::new(),
                method: String::new(),
                comment: String::new(),
                attributes: String::new(),
            })
            .collect(),
    ));
    assert!(view.enter("folder/"));
    view.select_all();
    view
}

fn endpoint(view: &Browser, source: bool) -> Endpoint<'_> {
    Endpoint::Archive {
        browser: view,
        path: if source { "left.zip" } else { "right.7z" },
        password: Some(if source { "test-source" } else { "test-target" }),
        codepage: Some(if source { 936 } else { 65001 }),
        revision: Some(if source {
            "reviewed-left"
        } else {
            "reviewed-right"
        }),
        editable: !source,
    }
}

#[test]
fn both_ends_keep_their_own_version_codepage_and_session_credentials() {
    let archive = archive();
    let copy = transfer(
        endpoint(&archive, true),
        endpoint(&archive, false),
        false,
        "rename",
        true,
    )
    .unwrap();
    assert_eq!(copy.operation, "archive-copy");
    assert_eq!(copy.path, "right.7z");
    assert_eq!(
        copy.options.reviewed_source.as_deref(),
        Some("reviewed-left")
    );
    assert_eq!(
        copy.options.reviewed_archive.as_deref(),
        Some("reviewed-right")
    );
    assert_eq!(copy.dest, "folder/");
    assert_eq!(copy.options.codepage, Some(65001));
    assert_eq!(copy.options.password.as_deref(), Some("test-target"));
    assert_eq!(copy.options.overwrite, "rename");
    assert!(!copy.options.preserve_input_atime);
    let source = copy.source_archive.unwrap();
    assert_eq!(source.folder, "folder/");
    assert_eq!(source.selected, ["folder/sub/", r"folder\a.txt"]);
    assert_eq!(source.codepage, Some(936));
    assert_eq!(source.password.as_deref(), Some("test-source"));
    assert_eq!(source.path, "left.zip");
}

#[test]
fn local_handoffs_are_explicit_and_preserve_atime_is_scoped_to_archive_adds() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    let target = dir.path().join("target");
    std::fs::create_dir(&source).unwrap();
    std::fs::create_dir(&target).unwrap();
    std::fs::write(source.join("sample"), b"test").unwrap();
    let mut left = LocalBrowser::open(source.to_str().unwrap()).unwrap();
    let right = LocalBrowser::open(target.to_str().unwrap()).unwrap();
    let archive = archive();
    assert!(transfer(
        Endpoint::Local(&left),
        Endpoint::Local(&right),
        false,
        "error",
        false
    )
    .is_err());
    left.select_all();
    for moving in [false, true] {
        let local = transfer(
            Endpoint::Local(&left),
            Endpoint::Local(&right),
            moving,
            "overwrite",
            true,
        )
        .unwrap();
        assert_eq!(local.operation, if moving { "fs-move" } else { "fs-copy" });
        assert_eq!(local.inputs, [source.join("sample").to_str().unwrap()]);
        assert_eq!(local.dest, target.to_str().unwrap());
        assert!(!local.options.preserve_input_atime);
        let add = transfer(
            Endpoint::Local(&left),
            endpoint(&archive, false),
            moving,
            "skip",
            true,
        )
        .unwrap();
        assert_eq!(
            add.operation,
            if moving {
                "archive-move"
            } else {
                "archive-add"
            }
        );
        assert_eq!(add.inputs, local.inputs);
        assert_eq!(add.dest, "folder/");
        assert_eq!(add.options.overwrite, "skip");
        assert_eq!(add.options.codepage, Some(65001));
        assert_eq!(
            add.options.reviewed_archive.as_deref(),
            Some("reviewed-right")
        );
        assert!(add.options.preserve_input_atime);
    }
    let export = transfer(
        endpoint(&archive, true),
        Endpoint::Local(&right),
        false,
        "rename",
        true,
    )
    .unwrap();
    assert_eq!(export.operation, "archive-export");
    assert_eq!(export.path, "left.zip");
    assert_eq!(export.dest, target.to_str().unwrap());
    assert!(export.options.password.is_none());
    assert_eq!(
        export.options.reviewed_source.as_deref(),
        Some("reviewed-left")
    );
    assert_eq!(
        export.source_archive.unwrap().password.as_deref(),
        Some("test-source")
    );
}

#[test]
fn confirmation_preflight_and_final_request_enforce_the_same_location_checks() {
    let mut view = archive();
    let source = endpoint(&view, true);
    let target = endpoint(&view, false);
    for policy in ["error", "overwrite", "rename", "skip"] {
        let operation = transfer_operation(source, target, false, policy).unwrap();
        assert_eq!(
            operation,
            transfer(source, target, false, policy, false)
                .unwrap()
                .operation
        );
    }
    for (destination, moving, policy) in [
        (source, false, "overwrite"),
        (target, true, "overwrite"),
        (target, false, "replace"),
    ] {
        assert_eq!(
            transfer_operation(source, destination, moving, policy).err(),
            transfer(source, destination, moving, policy, false).err(),
        );
    }
    view.clear_selection();
    assert!(transfer_operation(
        endpoint(&view, true),
        endpoint(&view, false),
        false,
        "overwrite"
    )
    .is_err());
}

#[test]
fn reject_ambiguous_actions_and_entries_outside_the_current_parent() {
    let mut view = archive();
    let source = endpoint(&view, true);
    let target = endpoint(&view, false);
    assert!(transfer(source, source, false, "error", false).is_err());
    assert!(transfer(source, target, true, "error", false).is_err());
    assert!(transfer(source, target, false, "unexpected", false).is_err());
    for (codepage, revision) in [
        (0, Some("good")),
        (65536, Some("good")),
        (936, None),
        (65001, Some("")),
    ] {
        let bad = Endpoint::Archive {
            browser: &view,
            path: "left.zip",
            password: None,
            codepage: Some(codepage),
            revision,
            editable: true,
        };
        assert!(transfer(bad, target, false, "error", false).is_err());
        assert!(transfer(source, bad, false, "error", false).is_err());
    }
    view.search("inner", Scope::Archive);
    view.select_all();
    assert!(transfer(
        endpoint(&view, true),
        endpoint(&view, false),
        false,
        "error",
        false
    )
    .is_err());
}

#[test]
fn create_names_and_link_changes_do_not_implicitly_overwrite_or_clear() {
    for name in [
        "",
        ".",
        "..",
        "../other",
        "nested/name",
        "folder\\name",
        "CON",
        "end.",
    ] {
        assert!(create_item("X:\\local", name, false).is_err());
        assert!(create_link("test", "X:\\local", name, LinkKind::Wsl).is_err());
    }
    let folder = create_item("X:\\local", "资料", true).unwrap();
    assert_eq!(folder.operation, "fs-create-directory");
    assert_eq!(folder.options.overwrite, "error");
    let link = create_link("../relative", "X:\\local", "shortcut", LinkKind::Wsl).unwrap();
    assert_eq!(link.wsl_target.as_deref(), Some("../relative"));
    assert!(link.path.is_empty());
    let mut reviewed = ReviewedLink {
        path: "X:\\local\\shortcut".into(),
        kind: LinkKind::Junction,
        target: "X:\\target".into(),
        print_target: String::new(),
        relative: false,
        can_edit: true,
        edit_reason: None,
        receipt: LinkReceipt {
            volume: "v".into(),
            file_id: "i".into(),
            tag: "t".into(),
            reparse_sha256: "opaque".into(),
        },
    };
    assert!(edit_link(&reviewed, LinkChange::Update("")).is_err());
    let clear = edit_link(&reviewed, LinkChange::ClearConfirmed).unwrap();
    assert_eq!(clear.operation, "fs-clear-link-data");
    assert!(clear.link_target.is_none());
    assert_eq!(clear.link_receipt.as_ref(), Some(&reviewed.receipt));
    let update = edit_link(&reviewed, LinkChange::Update("X:\\new")).unwrap();
    assert_eq!(update.operation, "fs-edit-link");
    assert_eq!(update.link_target.as_deref(), Some("X:\\new"));
    reviewed.can_edit = false;
    assert!(edit_link(&reviewed, LinkChange::ClearConfirmed).is_err());
}

fn stream_metadata(count: usize) -> StreamInventory {
    StreamInventory {
        path: "memory-source".into(),
        revision: "reviewed".into(),
        streams: (0..count)
            .map(|i| StreamInfo {
                name: format!("标注-{i}"),
                size: if i == 1 { (1 << 53) + 1 } else { 0 },
                allocated_size: 4096,
                export_name: format!("note-{i}.txt"),
            })
            .collect(),
    }
}

#[test]
fn stream_request_keeps_reviewed_source_revision_exact_sizes_and_edited_names() {
    let inventory = stream_metadata(2);
    let mapping = [(1, "更名.txt".into()), (0, "empty".into())];
    let request = export_streams(&inventory, "memory-output", &mapping).unwrap();
    assert_eq!(request.operation, "fs-export-streams");
    assert_eq!(request.options.overwrite, "error");
    assert_eq!(request.path, inventory.path);
    assert_eq!(request.stream_revision.as_deref(), Some("reviewed"));
    assert_eq!(request.dest, "memory-output");
    assert_eq!(request.stream_exports.len(), 2);
    for ((index, output), item) in mapping.iter().zip(&request.stream_exports) {
        let entry = &inventory.streams[*index];
        assert_eq!(item.name, entry.name);
        assert_eq!(item.size, entry.size);
        assert_eq!(&item.output_name, output);
    }
}

#[test]
fn stream_request_rejects_stale_missing_duplicate_and_unsafe_mappings() {
    let mut inventory = stream_metadata(2);
    for pairs in [
        vec![],
        vec![(2, "missing".into())],
        vec![(1, "one".into()), (1, "two".into())],
        vec![(0, "File.txt".into()), (1, "FILE.TXT".into())],
        vec![(0, "../outside".into())],
        vec![(1, "dir/name".into())],
        vec![(0, String::new())],
    ] {
        assert!(export_streams(&inventory, "memory-output", &pairs).is_err());
    }
    let mapping = [(1, "note".into())];
    assert!(export_streams(&inventory, "", &mapping).is_err());
    inventory.revision.clear();
    assert!(export_streams(&inventory, "memory-output", &mapping).is_err());
}

#[test]
fn stream_request_has_no_page_limit_below_the_service_maximum() {
    let inventory = stream_metadata(4097);
    let mapping = inventory
        .streams
        .iter()
        .enumerate()
        .map(|(i, e)| (i, e.export_name.clone()))
        .collect::<Vec<_>>();
    for count in [1, 129, 4096] {
        let request = export_streams(&inventory, "memory-output", &mapping[..count]).unwrap();
        assert_eq!(request.stream_exports.len(), count);
    }
    assert!(export_streams(&inventory, "memory-output", &mapping).is_err());
}

#[test]
fn transfer_receipt_does_not_assume_a_whole_retained_directory_or_a_new_copy() {
    let result = json!({
        "moved":1, "copied":0, "copied_directories":0, "skipped":1,
        "retained_sources":["source"], "metadata_not_merged":["source"],
        "retained_reasons":["保留未合并的数据"]
    });
    let (text, warning) = transfer_feedback(&result);
    assert!(warning);
    assert!(text.starts_with(&local_transfer_warning(&result).unwrap()));
    for expected in [
        "已移动 1 项",
        "部分内容",
        "保留未合并的数据",
        "附加数据未合并",
        "已跳过 1 项",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    assert!(!text.contains("来源完整保留"));
    assert!(!text.contains("目标副本已保留"));
    let skipped = transfer_notice(&json!({
        "moved":0, "skipped":1, "retained_sources":["source"]
    }));
    assert!(skipped.contains("已跳过 1 项"));
    assert!(!skipped.contains("目标副本已保留"));
    for key in ["copied", "copied_directories"] {
        let mut copied = result.clone();
        copied[key] = json!(1);
        assert!(transfer_notice(&copied).contains("目标副本已保留"));
    }
}

#[test]
fn transfer_receipt_recognizes_only_consistent_archive_skip_counts() {
    let summary = "已跳过 2 个同名项目，压缩包未修改。";
    let mut result = json!({
        "updated":"target.zip", "written":0, "skipped":2, "target_committed":false,
        "partial":true, "summary":summary
    });
    assert_eq!(skipped_archive_update(&result), Some((0, summary)));
    assert_eq!(transfer_feedback(&result), (summary.into(), true));
    result["written"] = json!(3);
    assert!(skipped_archive_update(&result).is_none());
    assert!(transfer_notice(&result).contains("已跳过 2 项。"));
}

#[test]
fn task_severity_uses_structured_outcomes_instead_of_localized_status_words() {
    let summary = "移动完成，已移动 4 项，保留来源 0 项，跳过 0 项";
    let (text, warning) = transfer_feedback(&json!({
        "summary": summary,
        "partial": false,
        "items": [{"status":"moved"}]
    }));
    assert_eq!(text, summary);
    assert!(!warning);
    let (text, warning) = transfer_feedback(&json!({
        "summary": "部分移动完成",
        "partial": true,
        "errors": ["意外中断"]
    }));
    assert!(warning);
    assert!(text.contains("意外中断"));
    assert!(transfer_feedback(&json!({"items":[{"status":"uncertain"}]})).1);
}

#[test]
fn partial_results_prioritize_preserved_sources_and_unknown_outcomes() {
    let text = transfer_notice(&json!({"summary":"部分移动完成，压缩包已保存","items":[
        {"source":"X:/fake/one","status":"copied_retained","reason":"额外数据"},
        {"source":"X:/fake/done","status":"moved"},
        {"source":"X:/fake/two","status":"uncertain","reason":"结果待确认"}
    ], "input_atime":{"unavailable_handles":1,"backend_best_effort":true}}));
    for part in [
        "部分移动",
        "one",
        "额外数据",
        "two",
        "结果待确认",
        "访问时间保护",
    ] {
        assert!(text.contains(part));
    }
    for part in ["done", "copied_retained", "X:/fake"] {
        assert!(!text.contains(part));
    }
    let text = transfer_notice(
        &json!({"moved":2,"copied":1,"retained_sources":["x"],"retained_reasons":["保留依据"],"skipped":3}),
    );
    for part in ["已移动 2", "1 个源项目仍保留", "保留依据", "已跳过 3"] {
        assert!(text.contains(part));
    }
    assert!(same_directory("C:/", "c:\\"));
    assert!(!same_directory("C:", "C:/"));
    assert!(same_directory("C:/Foo/", "c:\\foo"));
}
