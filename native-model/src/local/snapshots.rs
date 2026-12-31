//! In-memory directory pages only. Never enumerate the synthetic paths.
use super::*;

fn folder(stamp: &str) -> Contents {
    let path = r"X:\virtual";
    let entries = ["a.txt", "b.txt"]
        .into_iter()
        .map(|name| LocalEntry {
            name: name.to_owned(),
            path: format!(r"{path}\{name}"),
            is_dir: false,
            linked: false,
            size: 5,
            revision: "32:5:77".into(),
        })
        .collect();
    Contents {
        path: path.into(),
        parent: None,
        revision: stamp.into(),
        total: 2,
        loaded: 2,
        next: None,
        linked: false,
        pages: vec![Page {
            start: 0,
            entries: Arc::new(entries),
        }],
    }
}

fn filtered() -> LocalBrowser {
    let mut view = LocalBrowser::from_contents(folder("42:10:11"));
    view.select(0, false, false);
    view.search("b.txt", Scope::Folder);
    view.select(0, false, false);
    view
}

#[test]
fn unverified_receipt_removes_only_its_selection_in_both_views() {
    let mut view = LocalBrowser::from_contents(folder("42:10:11"));
    view.select(0, false, false);
    view.select(1, true, false);
    view.search("b.txt", Scope::Folder);
    view.select(0, false, false);
    view.forget_unverified_output(r"X:\virtual\b.txt");
    assert_eq!(view.query(), "b.txt");
    assert_eq!(view.selection_len(), 0);
    assert_eq!((view.cursor(), view.anchor()), (None, None));
    view.search("", Scope::Folder);
    assert_eq!(view.selected_paths(), [r"X:\virtual\a.txt"]);
    assert_eq!(view.cursor(), None);

    let mut view = filtered();
    view.forget_unverified_output(r"X:\virtual\a.txt");
    assert_eq!(view.selected_paths(), [r"X:\virtual\b.txt"]);
    assert_eq!(view.cursor(), Some(0));
    view.search("", Scope::Folder);
    assert_eq!(view.selection_len(), 0);
}

#[test]
fn replacement_directory_cannot_inherit_either_projection_or_focus() {
    for stamp in [
        "42:11:11",
        "43:10:11",
        "",
        "42:0:11",
        "42:10:x",
        "42:10:11:12",
    ] {
        let mut view = filtered();
        let outcome = view.refresh_from(Ok(folder(stamp)), || true).unwrap();
        assert_eq!(outcome, (1, true), "{stamp}");
        assert_eq!(view.query(), "b.txt");
        assert_eq!(view.len(), 1);
        for _ in 0..2 {
            assert_eq!(view.selection_len(), 0);
            assert_eq!(view.cursor(), None);
            assert_eq!(view.anchor(), None);
            view.search("", Scope::Folder);
        }
        assert_eq!(view.len(), 2);
    }
}

#[test]
fn changing_only_folder_time_preserves_independent_filtered_selections() {
    let mut view = filtered();
    let outcome = view.refresh_from(Ok(folder("42:10:12")), || true).unwrap();
    assert_eq!(outcome, (0, false));
    assert_eq!(view.selected_paths(), [r"X:\virtual\b.txt"]);
    assert_eq!(view.cursor(), Some(0));
    view.search("", Scope::Folder);
    assert_eq!(view.selected_paths(), [r"X:\virtual\a.txt"]);
    assert_eq!(view.cursor(), Some(0));
}

#[test]
fn cancelled_refresh_keeps_live_rows_but_confirmed_failure_invalidates_them() {
    let mut view = filtered();
    assert!(view.refresh_while(|| false).is_err());
    assert!(view.refresh_from(Ok(folder("42:12:66")), || false).is_err());
    assert_eq!(view.selected_paths(), [r"X:\virtual\b.txt"]);
    assert_eq!(view.revision(), "42:10:11");
    assert!(view.refresh_from(Err("已移除".into()), || true).is_err());
    assert!(view.failed());
    assert!(view.is_empty());
    assert!(view.revision().is_empty());
    assert_eq!(view.selection_len(), 0);
}

fn receipt(name: &str) -> LocalEntry {
    LocalEntry {
        path: format!(r"X:\virtual\{name}"),
        name: name.into(),
        is_dir: false,
        linked: false,
        size: 5,
        revision: "32:5:77".into(),
    }
}

fn cursor(name: &str) -> BrowseCursor {
    serde_json::from_value(serde_json::json!({
        "revision":"42:10:11",
        "directory":false,
        "name":name.encode_utf16().collect::<Vec<_>>()
    }))
    .unwrap()
}

fn paged(total: usize) -> LocalBrowser {
    let mut view = filtered();
    let data = Arc::make_mut(&mut view.source.contents);
    data.total = total;
    data.next = Some(cursor("b.txt"));
    view
}

fn append(view: &mut LocalBrowser, name: &str) -> Result<bool, String> {
    let data = Arc::make_mut(&mut view.source.contents);
    data.append(Directory {
        path: data.path.clone(),
        parent: None,
        revision: data.revision.clone(),
        total: data.total,
        next: (data.total > data.loaded + 1).then(|| cursor(name)),
        entries: vec![receipt(name)],
    })?;
    view.reproject();
    Ok(true)
}

fn no_read(_: &mut LocalBrowser) -> Result<bool, String> {
    panic!("unexpected continuation")
}

#[test]
fn checkbox_range_restores_mixed_rows_and_never_crosses_projections() {
    let mut view = paged(3);
    append(&mut view, "c.txt").unwrap();
    view.search("", Scope::Folder);
    view.select(1, false, false);
    view.select(2, true, false);
    let mut range = view.start_check_range(1).unwrap();
    assert!(view.extend_check_range(&mut range, 2));
    assert_eq!(view.selection_len(), 0);
    assert!(view.extend_check_range(&mut range, 0));
    assert_eq!(view.selected_indices().collect::<Vec<_>>(), [2]);
    view.cancel_check_range(range);
    assert_eq!(view.selected_indices().collect::<Vec<_>>(), [1, 2]);
    assert_eq!(view.cursor(), Some(2));
    let mut range = view.start_check_range(0).unwrap();
    assert!(view.extend_check_range(&mut range, 2));
    assert_eq!(view.selection_len(), 3);
    view.search("a.txt", Scope::Folder);
    assert!(!view.extend_check_range(&mut range, 0));
    view.cancel_check_range(range);
    assert_eq!(view.selection_len(), 1);
}

#[test]
fn reveal_batch_is_atomic_across_pages_and_preserves_a_filtered_selection_on_error() {
    let mut view = paged(3);
    let mut bad = receipt("a.txt");
    bad.revision.push('0');
    for items in [[bad, receipt("b.txt")], [receipt("a.txt"), receipt("a.txt")]] {
        assert!(view.reveal_batch_with(&items, || true, no_read).is_err());
        assert_eq!(view.query(), "b.txt");
        assert_eq!(view.selected_paths(), [r"X:\virtual\b.txt"]);
    }
    let batch = [receipt("c.txt"), receipt("a.txt")];
    view.reveal_batch_with(&batch, || true, |v| append(v, "c.txt")).unwrap();
    assert_eq!(view.selected_paths(), [r"X:\virtual\a.txt", r"X:\virtual\c.txt"]);
    assert_eq!(view.cursor(), Some(0));
}

#[test]
fn reveal_requires_the_complete_receipt_even_for_a_hidden_loaded_row() {
    let mut view = paged(3);
    for field in 0..6 {
        let mut item = receipt("a.txt");
        match field {
            0 => item.revision.push('1'),
            1 => item.size += 1,
            2 => item.is_dir = true,
            3 => item.name = "other.txt".into(),
            4 => item.linked = true,
            _ => item.path = r"X:\different\a.txt".into(),
        }
        assert!(view.reveal_with(&item, || true, no_read).is_err());
        assert_eq!(view.query(), "b.txt");
        assert_eq!(view.selected_paths(), [r"X:\virtual\b.txt"]);
    }
    view.reveal_with(&receipt("a.txt"), || true, no_read)
        .unwrap();
    assert_eq!(view.query(), "");
    assert_eq!(view.selected_paths(), [r"X:\virtual\a.txt"]);
    assert_eq!(view.cursor(), view.position(r"X:\virtual\a.txt"));
}

#[test]
fn reveal_finds_a_new_item_on_the_next_page_in_the_current_sort_order() {
    let mut view = paged(3);
    view.sort(crate::Column::Name, true);
    view.reveal_with(&receipt("c.txt"), || true, |v| append(v, "c.txt"))
        .unwrap();
    assert_eq!(view.loaded(), 3);
    assert_eq!(view.query(), "");
    assert_eq!(view.selected_paths(), [r"X:\virtual\c.txt"]);
    assert_eq!(view.cursor(), Some(0));
}

#[test]
fn later_pages_do_not_take_focus_or_discard_the_already_loaded_page() {
    let mut view = paged(4);
    let error = view
        .reveal_with(&receipt("d.txt"), || true, |v| append(v, "c.txt"))
        .unwrap_err();
    assert!(error.contains("继续加载"));
    assert_eq!(view.loaded(), 3);
    assert!(view.has_more());
    append(&mut view, "d.txt").unwrap();
    assert_eq!(view.query(), "b.txt");
    assert_eq!(view.selected_paths(), [r"X:\virtual\b.txt"]);
    view.search("", Scope::Folder);
    assert_eq!(view.selected_paths(), [r"X:\virtual\a.txt"]);
}

#[test]
fn cancelled_or_failed_reveal_does_not_commit_a_partial_view() {
    let mut view = paged(3);
    let item = receipt("c.txt");
    let current = std::cell::Cell::new(true);
    assert!(view.reveal_with(&item, || false, no_read).is_err());
    assert!(view
        .reveal_with(&item, || true, |_| Err("已更改".into()))
        .is_err());
    assert!(view
        .reveal_with(
            &item,
            || current.get(),
            |v| {
                current.set(false);
                append(v, "c.txt")
            }
        )
        .is_err());
    assert_eq!(view.loaded(), 2);
    assert_eq!(view.query(), "b.txt");
    assert_eq!(view.selected_paths(), [r"X:\virtual\b.txt"]);
}
