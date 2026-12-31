use qing_model::{Browser, Column, Entry, Move, Scope, Summary};
use std::sync::Arc;

fn file(name: &str) -> Entry {
    Entry {
        name: name.into(),
        size: 12,
        packed_size: 9,
        size_known: true,
        is_dir: false,
        crc: "12345678".into(),
        encrypted: true,
        modified: "2025-01-02 03:04:05Z".into(),
        created: "2024-01-02 03:04:05Z".into(),
        accessed: "2026-01-02 03:04:05Z".into(),
        method: "Deflate".into(),
        comment: "original".into(),
        attributes: "A".into(),
    }
}

fn directory(path: &str) -> Entry {
    Entry {
        is_dir: true,
        encrypted: false,
        comment: "folder".into(),
        ..file(path)
    }
}

fn browser(names: &[&str]) -> Browser {
    Browser::new(Arc::new(names.iter().copied().map(file).collect()))
}

fn names(view: &Browser) -> Vec<&str> {
    (0..view.len()).map(|i| view.row(i).unwrap().name).collect()
}

#[test]
fn member_offsets_cover_canonical_paths_and_late_aliases() {
    for last in ["folder/c.txt", r".\folder\c.txt"] {
        let members = Arc::new(vec![file("a.txt"), file("folder/b.txt"), file(last)]);
        let view = Browser::new(members.clone());
        let index = view.member_index();
        let names = ["a.txt", "folder/b.txt", "folder/c.txt"];
        assert_eq!(view.archive_members().map(|(key, _)| key).collect::<Vec<_>>(), names);
        for (i, key) in names.into_iter().enumerate() {
            let (name, entry) = index.get(i).unwrap();
            assert_eq!(name, key);
            assert!(std::ptr::eq(entry, &members[i]));
        }
        assert!(index.get(3).is_none());
    }
}

#[test]
fn member_offsets_share_entries_and_aliases_across_navigation() {
    let mut view = Browser::new(Arc::new(vec![
        file(r".\here\cover.jpg"),
        directory("here"),
        file("root.png"),
        file("./here/inside.png"),
    ]));
    let index = view.member_index();
    let names = ["here/cover.jpg", "here/", "root.png", "here/inside.png"];
    assert!(view.enter("here/"));
    for (i, (key, entry)) in view.archive_members().enumerate() {
        let (actual, item) = index.get(i).unwrap();
        assert_eq!(key, names[i]);
        assert_eq!(actual, key);
        assert!(std::ptr::eq(actual, key));
        assert!(std::ptr::eq(entry, item));
    }
    drop(view);
    assert_eq!(index.get(0).unwrap().1.name, r".\here\cover.jpg");
    assert!(index.get(1).unwrap().1.is_dir);
    assert_eq!(index.get(3).unwrap().0, names[3]);
    assert!(index.get(4).is_none() && index.get(usize::MAX).is_none());
}

#[test]
fn extraction_checks_exact_members_descendants_and_separately_encrypted_directories() {
    for reverse in [false, true] {
        let mut members = vec![
            Entry {
                encrypted: false,
                ..file("public/readme.txt")
            },
            Entry {
                encrypted: false,
                ..file("priv/readme.txt")
            },
            file(r".\private\nested\protected.txt"),
            Entry {
                encrypted: false,
                ..file("private/public.txt")
            },
            Entry {
                encrypted: true,
                ..directory("separately-encrypted/")
            },
            directory("private/nested/"),
        ];
        if reverse {
            members.reverse();
        }
        let mut b = Browser::new(Arc::new(members));
        assert!(b.archive_has_encrypted_members());
        assert!(b.folder_has_encrypted_members());
        assert!(!b.selection_has_encrypted_members());
        b.select(b.position("public/").unwrap(), false, false);
        b.select(b.position("priv/").unwrap(), true, false);
        assert!(!b.selection_has_encrypted_members());
        b.select(b.position("private/").unwrap(), true, false);
        assert!(b.selection_has_encrypted_members());
        b.select(b.position("private/").unwrap(), true, false);
        assert!(!b.selection_has_encrypted_members());
        b.select(b.position("separately-encrypted/").unwrap(), false, false);
        assert!(b.selection_has_encrypted_members());
        assert!(b.enter("public"));
        assert!(!b.folder_has_encrypted_members());
        assert!(b.enter("private"));
        b.select(b.position("private/public.txt").unwrap(), false, false);
        assert!(b.folder_has_encrypted_members());
        assert!(!b.selection_has_encrypted_members());
        b.search("protected", Scope::Archive);
        b.select_all();
        assert!(b.selection_has_encrypted_members());
        b.invert_selection();
        assert!(!b.selection_has_encrypted_members());
    }
}

#[test]
fn protection_bitmap_handles_word_boundaries_refresh_and_flat_view() {
    let mut members = (0..193)
        .map(|i| directory(&format!("folder{i}/")))
        .collect::<Vec<_>>();
    for i in [0, 62, 63, 64, 126, 127, 128, 191] {
        members.push(file(&format!("folder{i}/item")));
    }
    let mut b = Browser::new(Arc::new(members));
    for i in 0..193 {
        b.select(b.position(&format!("folder{i}/")).unwrap(), false, false);
        assert_eq!(
            b.selection_has_encrypted_members(),
            [0, 62, 63, 64, 126, 127, 128, 191].contains(&i)
        );
    }
    b.set_flat(true);
    b.select_all();
    assert!(b.selection_has_encrypted_members());
    b.refresh(Arc::new(vec![directory("folder0/")]));
    assert!(!b.archive_has_encrypted_members());
    assert!(!b.folder_has_encrypted_members());
    b.select_all();
    assert!(!b.selection_has_encrypted_members());
}

#[test]
fn add_targets_include_hidden_and_implied_children_of_the_actual_folder() {
    let mut b = browser(&["work/文档/合同.txt", "work/hidden.pdf", "outside.txt"]);
    assert!(b.enter("work/"));
    b.set_flat(true);
    b.search("outside", Scope::Archive);
    let mut children = b.child_names().collect::<Vec<_>>();
    children.sort();
    assert_eq!(children, ["hidden.pdf", "文档"]);
}

#[test]
fn implied_paths_do_not_inherit_child_metadata_or_mutate_the_original() {
    for reversed in [false, true] {
        let mut entries = vec![
            file(r".\a\b\c.txt"),
            directory("a/b"),
            directory("empty/"),
            file("root.txt"),
        ];
        if reversed {
            entries.reverse();
        }
        let entries = Arc::new(entries);
        let mut view = Browser::new(entries.clone());
        assert!(Arc::ptr_eq(view.entries(), &entries));
        assert_eq!(view.file_count(), 2);
        assert_eq!(view.folder_count(), 3);
        assert_eq!(names(&view), ["a/", "empty/", "root.txt"]);
        let a = view.row(0).unwrap();
        assert!(a.is_dir && a.entry.is_none() && !a.encrypted);
        assert_eq!(a.size, Some(0));
        view.select(0, false, false);
        assert_eq!(view.selected_names(), ["a/"]);
        assert_eq!(
            view.summary(),
            Summary {
                files: 1,
                directories: 1,
                encrypted: 1,
                bytes: 12,
                unknown: 0
            }
        );
        assert!(view.enter("a"));
        assert_eq!(view.row(0).unwrap().entry.unwrap().comment, "folder");
        view.set_flat(true);
        let child = view.row(1).unwrap();
        assert_eq!(child.name, "a/b/c.txt");
        assert_eq!(child.entry.unwrap().name, r".\a\b\c.txt");
        assert!(view.check_paths().is_ok());
        assert!(view.enter("a/b/"));
        view.select_all();
        assert_eq!(view.selected_names(), ["a/b/c.txt"]);
        assert!(view.up());
        assert_eq!(view.folder(), "a/");
        assert!(view.back());
        assert_eq!(view.folder(), "a/b/");
        assert!(view.forward());
        assert!(view.back());
        assert!(!view.enter("missing/"));
        assert!(view.enter("empty/"));
        assert!(!view.forward());
        assert!(view.is_empty());
    }
}

#[test]
fn directories_first_and_unknown_values_last_even_when_descending() {
    let mut view = Browser::new(Arc::new(vec![
        directory("folder/"),
        Entry {
            size: 0,
            size_known: false,
            packed_size: 0,
            crc: String::new(),
            ..file("unknown.txt")
        },
        Entry {
            size: 0,
            packed_size: 0,
            crc: "11111111".into(),
            ..file("empty.txt")
        },
        Entry {
            size: 9,
            packed_size: 4,
            crc: "FFFFFFFF".into(),
            ..file("data.zip")
        },
    ]));
    for column in [Column::Size, Column::PackedSize, Column::Crc] {
        view.sort(column, false);
        assert_eq!(
            names(&view),
            ["folder/", "empty.txt", "data.zip", "unknown.txt"]
        );
        view.sort(column, true);
        assert_eq!(
            names(&view),
            ["folder/", "data.zip", "empty.txt", "unknown.txt"]
        );
        assert_eq!(view.row(2).unwrap().packed_size, Some(0));
        assert_eq!(view.row(3).unwrap().packed_size, None);
        assert_eq!(view.row(3).unwrap().size, None);
    }
    view.sort(Column::Type, false);
    assert_eq!(
        names(&view),
        ["folder/", "empty.txt", "unknown.txt", "data.zip"]
    );
    let tar = Browser::new(Arc::new(vec![Entry {
        size: 0,
        packed_size: 0,
        method: "TAR + gzip".into(),
        ..file("empty")
    }]));
    assert!(tar.row(0).unwrap().shared_compression());
    assert_eq!(tar.row(0).unwrap().packed_size, None);
}

#[test]
fn metadata_columns_sort_independently_with_missing_text_last() {
    fn item(name: &str, method: &str, attributes: &str, comment: &str, encrypted: bool) -> Entry {
        Entry {
            method: method.into(),
            attributes: attributes.into(),
            comment: comment.into(),
            encrypted,
            ..file(name)
        }
    }

    let mut view = Browser::new(Arc::new(vec![
        item("c", "Deflate", "", "one", true),
        item("a", "Store", "H", "", true),
        directory("folder/"),
        item("d", "Deflate", "A", "one", false),
        item("b", "", "R", "two", false),
    ]));
    // Missing text stays last, while false is a real encryption value.
    // Ties follow the name direction within each primary key.
    for (column, ascending, descending) in [
        (Column::Method, ["c", "d", "a", "b"], ["a", "d", "c", "b"]),
        (
            Column::Attributes,
            ["d", "a", "b", "c"],
            ["b", "a", "d", "c"],
        ),
        (Column::Comment, ["c", "d", "b", "a"], ["b", "d", "c", "a"]),
        (
            Column::Encrypted,
            ["b", "d", "a", "c"],
            ["c", "a", "d", "b"],
        ),
    ] {
        for (reverse, expected) in [(false, ascending), (true, descending)] {
            view.sort(column, reverse);
            let sorted = names(&view);
            assert_eq!(sorted[0], "folder/");
            assert_eq!(&sorted[1..], &expected, "{column:?}, descending={reverse}");
        }
    }
}

#[test]
fn each_timestamp_orders_independently_with_invalid_values_last() {
    let mut view = Browser::new(Arc::new(vec![
        Entry {
            modified: String::new(),
            created: "invalid".into(),
            accessed: "no".into(),
            ..file("unknown")
        },
        Entry {
            modified: "2025-01-01 00:00:00Z".into(),
            created: "2026-01-01".into(),
            accessed: "2027-02-02".into(),
            ..file("a")
        },
        Entry {
            modified: "2025-01-02 00:00:00Z".into(),
            created: "2025-02-01".into(),
            accessed: "2027-03-02".into(),
            ..file("b")
        },
    ]));
    for (column, first, last) in [
        (Column::Modified, "a", "b"),
        (Column::Created, "b", "a"),
        (Column::Accessed, "a", "b"),
    ] {
        view.sort(column, false);
        assert_eq!(names(&view), [first, last, "unknown"]);
        view.sort(column, true);
        assert_eq!(names(&view), [last, first, "unknown"]);
    }
}

#[test]
fn stable_cursor_anchor_and_logical_grid_ranges_survive_reordering() {
    let mut view = Browser::new(Arc::new(
        (0..1000).map(|i| file(&format!("file{i:03}"))).collect(),
    ));
    view.select(2, false, false);
    assert_eq!(view.move_cursor(Move::End, 1, 9, false, true), Some(999));
    assert_eq!(view.selection_len(), 998);
    assert_eq!(view.move_cursor(Move::Home, 1, 9, true, false), Some(0));
    assert_eq!(view.selection_len(), 998);
    assert_eq!(view.move_cursor(Move::Down, 1, 9, false, true), Some(1));
    assert_eq!(view.selected_names(), ["file001", "file002"]);
    assert_eq!(view.anchor(), Some(2));
    view.sort(Column::Name, true);
    assert_eq!(view.cursor(), Some(998));
    assert_eq!(view.anchor(), Some(997));
    view.context_select(997);
    assert_eq!(view.selection_len(), 2);
    view.context_select(5);
    assert_eq!(view.selection_len(), 1);
    assert_eq!(
        view.move_cursor(Move::PageDown, 3, 4, false, false),
        Some(17)
    );
    assert_eq!(view.move_cursor(Move::Up, 3, 4, false, false), Some(14));
    view.select(14, true, false);
    assert_eq!(view.selection_len(), 0);
    view.select(usize::MAX, true, true);
    assert_eq!(view.cursor(), Some(14));
}

#[test]
fn ctrl_shift_appends_to_disjoint_selection_without_moving_the_anchor() {
    let mut view = Browser::new(Arc::new(
        (0..2050).map(|i| file(&format!("item{i:04}"))).collect(),
    ));
    for columns in [1, 5] {
        view.select(5, false, false);
        view.select(128, true, false);
        view.select(2048, true, true);
        let expected = std::iter::once(5).chain(128..=2048);
        assert!(view.selected_indices().eq(expected));
        assert_eq!(view.selection_len(), 1922);
        assert_eq!((view.anchor(), view.cursor()), (Some(128), Some(2048)));

        // A context click inside the range moves only the cursor. A plain
        // Shift click across the original anchor replaces both old ranges.
        view.context_select(1024);
        assert_eq!((view.anchor(), view.cursor()), (Some(128), Some(1024)));
        view.select(64, false, true);
        assert!(view.selected_indices().eq(64..=128));
        assert_eq!((view.anchor(), view.cursor()), (Some(128), Some(64)));

        view.select(3, true, false);
        let page_end = 3 + columns * 9;
        assert_eq!(
            view.move_cursor(Move::PageDown, columns, 9, true, true),
            Some(page_end)
        );
        assert!(view.selected_indices().eq((3..=page_end).chain(64..=128)));
        assert_eq!((view.anchor(), view.cursor()), (Some(3), Some(page_end)));
        assert_eq!(
            view.move_cursor(Move::Home, columns, 9, true, true),
            Some(0)
        );
        assert!(view.selected_indices().eq((0..=page_end).chain(64..=128)));
        assert_eq!((view.anchor(), view.cursor()), (Some(3), Some(0)));
        view.select(64, true, false);
        assert!(view.selected_indices().eq((0..=page_end).chain(65..=128)));
        assert_eq!(view.selection_len(), page_end + 65);
        assert_eq!((view.anchor(), view.cursor()), (Some(64), Some(64)));
    }
}

#[test]
fn ctrl_arrows_keep_selection_and_anchor_in_lists_and_grids() {
    let mut view = Browser::new(Arc::new(
        (0..41).map(|n| file(&format!("row-{n:02}.txt"))).collect(),
    ));
    for columns in [1, 5] {
        view.select(1, false, false);
        view.select(3, true, false);
        let original = view.selected_names();
        for (key, expected) in [
            (Move::Right, 4),
            (Move::Down, 4 + columns),
            (Move::Left, 3 + columns),
            (Move::Up, 3),
            (Move::End, 40),
            (Move::Down, 40),
            (Move::Home, 0),
            (Move::Up, 0),
        ] {
            assert_eq!(
                view.move_cursor(key, columns, 4, true, false),
                Some(expected)
            );
            assert_eq!(view.cursor(), Some(expected));
            assert_eq!(view.anchor(), Some(3));
            assert_eq!(view.selected_names(), original);
        }
        // At the boundary, a plain key still collapses the multi-selection.
        assert_eq!(
            view.move_cursor(Move::Up, columns, 4, false, false),
            Some(0)
        );
        assert_eq!(view.anchor(), Some(0));
        assert_eq!(view.selected_names(), ["row-00.txt"]);
    }
}

#[test]
fn focusing_a_row_moves_the_cursor_and_keeps_the_original_range_anchor() {
    let mut view = browser(&["a", "b", "c", "d", "e"]);
    view.select(0, false, false);
    view.select(2, true, false);
    assert!(view.focus(4));
    assert!(view.focus(4));
    assert!(!view.focus(5));
    assert_eq!(view.cursor(), Some(4));
    assert_eq!(view.anchor(), Some(2));
    assert_eq!(view.selected_names(), ["a", "c"]);
    view.select(3, false, true);
    assert_eq!(view.selected_names(), ["c", "d"]);
}

#[test]
fn selection_and_sort_agree_on_compound_types_without_reinterpreting_names() {
    let mut view = browser(&[
        "a.7z.001",
        "c.zip.001",
        "z.7Z.002",
        "b.001",
        "notes.7Z 分卷",
        "part.7z.001.txt",
        "input.tar.gz",
        "测试.TAR.GZ",
        "data.gz",
        "file.7z",
    ]);
    let a = view.position("a.7z.001").unwrap();
    let row = view.row(a).unwrap();
    assert_eq!(row.extension(), "001");
    assert_eq!(row.type_label(), "7Z 分卷");
    view.select_type(a, true);
    assert_eq!(view.selected_names(), ["a.7z.001", "z.7Z.002"]);
    view.select_type(a, false);
    view.select_type(view.position("测试.TAR.GZ").unwrap(), true);
    assert_eq!(view.selection_len(), 2);
    assert!(view
        .selected_names()
        .iter()
        .any(|name| name == "input.tar.gz"));
    view.select_type(view.position("input.tar.gz").unwrap(), false);
    assert_eq!(view.selection_len(), 0);
    for reverse in [false, true] {
        view.sort(Column::Type, reverse);
        let at = |name| view.position(name).unwrap();
        assert_eq!(at("input.tar.gz").abs_diff(at("测试.TAR.GZ")), 1);
        assert_eq!(at("a.7z.001").abs_diff(at("z.7Z.002")), 1);
    }
    view.select_mask("*.001", true);
    assert_eq!(view.selection_len(), 3);
}

#[test]
fn masks_and_types_apply_to_visible_leaf_names_only() {
    let mut view = browser(&[
        "left/report.TXT",
        "right/note.txt",
        "left/data.zip",
        "LICENSE",
        "README",
        "dir.txt/a.jpg",
    ]);
    view.set_flat(true);
    view.select_type(view.position("left/report.TXT").unwrap(), true);
    assert_eq!(view.selection_len(), 2);
    view.select_mask("*.txt", false);
    assert_eq!(view.selection_len(), 0);
    view.select_type(view.position("LICENSE").unwrap(), true);
    assert_eq!(view.selected_names(), ["LICENSE", "README"]);
    view.select_mask("*.TXT", true);
    assert_eq!(view.selection_len(), 5);
    view.invert_selection();
    assert_eq!(
        view.selected_names(),
        ["left/", "right/", "dir.txt/a.jpg", "left/data.zip"]
    );
}

#[test]
fn scoped_search_can_expand_restore_and_locate_across_collapsed_parents() {
    let mut view = browser(&[
        "甲目录/草稿.txt",
        "乙目录\\版本\\报告.txt",
        "乙目录/版本/图片.png",
    ]);
    assert!(view.enter("甲目录/"));
    view.select(0, false, false);
    let before = view.clone();
    view.search("报告", Scope::Folder);
    assert!(view.is_empty() && view.selection_len() == 0);
    view.search("报告", Scope::Archive);
    assert_eq!(names(&view), ["乙目录/版本/报告.txt"]);
    view.search("", Scope::Folder);
    assert_eq!(view.selected_names(), ["甲目录/草稿.txt"]);
    assert_eq!(view.cursor(), Some(0));
    assert!(view.toggle_tree("乙目录/"));
    view.search("版本/报告.TXT", Scope::Archive);
    assert!(view.locate(0));
    assert_eq!(view.folder(), "乙目录/版本/");
    assert_eq!(view.query(), "");
    assert_eq!(view.selected_names(), ["乙目录/版本/报告.txt"]);
    assert!(view.tree_position("乙目录/版本/").is_some());
    assert_eq!(before.selected_names(), ["甲目录/草稿.txt"]);
    assert_eq!(before.folder(), "甲目录/");
}

#[test]
fn tree_hides_only_descendants_and_keeps_keyboard_position_and_accessible_ordinals() {
    let mut view = browser(&["a/b/a/file", "a/c/file", "ab/d/file", "z/file"]);
    assert_eq!(view.tree_len(), 8);
    let row = view.tree_row(1).unwrap();
    assert_eq!(
        (row.leaf, row.depth, row.position, row.siblings),
        ("a", 1, 1, 3)
    );
    assert_eq!(view.tree_move(1, Move::Right, 1), Some(2));
    assert!(view.toggle_tree("a/b/"));
    assert!(view.toggle_tree("a/"));
    assert_eq!(view.tree_len(), 5);
    assert_eq!(view.tree_row(2).unwrap().path, "ab/");
    assert_eq!(view.tree_move(1, Move::Right, 1), Some(1));
    assert_eq!(view.tree_len(), 7);
    assert_eq!(view.tree_move(2, Move::Left, 1), Some(1));
    assert_eq!(view.tree_move(0, Move::Left, 1), Some(0));
    assert_eq!(view.tree_len(), 1);
    assert!(view.enter("a/b/a/"));
    assert_eq!(view.tree_len(), 8);
    assert!(!browser(&[]).tree_row(0).unwrap().has_children);
}

#[test]
fn stale_results_do_not_replace_a_view_and_new_revision_clears_its_selection() {
    let mut view = browser(&["top/item10", "top/item1", "top/item2", "top/sub/file"]);
    view.enter("top/");
    assert_eq!(
        names(&view),
        ["top/sub/", "top/item1", "top/item10", "top/item2"]
    );
    view.set_flat(true);
    assert_eq!(
        names(&view),
        [
            "top/sub/",
            "top/sub/file",
            "top/item1",
            "top/item2",
            "top/item10"
        ]
    );
    view.select(2, false, false);
    let calls = std::cell::Cell::new(0);
    assert!(!view.search_while("item", Scope::Folder, || {
        calls.set(calls.get() + 1);
        calls.get() < 3
    }));
    assert_eq!(view.selected_names(), ["top/item1"]);
    assert_eq!(view.query(), "");
    view.enter("top/sub/");
    view.select_all();
    view.refresh(Arc::new(vec![file("top/new")]));
    assert_eq!(view.folder(), "");
    assert_eq!(view.selection_len(), 0);
    assert_eq!(view.cursor(), None);
    assert_eq!(names(&view), ["top/", "top/new"]);
    assert!(view.enter("top/"));
    view.refresh_from(browser(&["top/refreshed"]));
    assert_eq!(view.folder(), "top/");
    assert_eq!(names(&view), ["top/refreshed"]);
}

#[test]
fn totals_count_selected_descendants_once_without_u64_overflow() {
    let mut view = Browser::new(Arc::new(vec![
        Entry {
            size: u64::MAX,
            ..file("dir/huge-a")
        },
        Entry {
            size: u64::MAX,
            ..file("dir/huge-b")
        },
        Entry {
            size_known: false,
            ..file("dir/unknown")
        },
        file("dir2/other"),
    ]));
    view.set_flat(true);
    view.select(view.position("dir/").unwrap(), false, false);
    view.select(view.position("dir/huge-a").unwrap(), true, false);
    assert_eq!(
        view.summary(),
        Summary {
            files: 3,
            directories: 0,
            bytes: u128::from(u64::MAX) * 2,
            unknown: 1,
            encrypted: 3
        }
    );
    assert_eq!(view.all_summary().files, 4);
}

#[test]
fn alias_ambiguity_is_visible_and_cannot_authorize_a_path_operation() {
    let view = browser(&["a", "./a"]);
    assert_eq!(view.len(), 2);
    assert!(view.check_paths().is_err());
    assert!(browser(&["/a"]).check_paths().is_err());
    assert!(browser(&["a//b"]).check_paths().is_err());
}

#[test]
fn deeply_nested_names_use_iterative_indexing_and_projection() {
    let nested = format!("{}file.txt", "a/".repeat(4096));
    let mut view = browser(&[&nested]);
    assert_eq!(view.tree_len(), 4097);
    assert!(view.enter(nested.strip_suffix("file.txt").unwrap()));
    assert_eq!(view.row(0).unwrap().leaf, "file.txt");
    assert!(view.toggle_tree(""));
    assert_eq!(view.tree_len(), 1);
}

#[test]
fn focused_search_result_and_keyboard_context_do_not_retarget_existing_selection() {
    let mut view = browser(&["A/doc.txt", "B/doc.txt", "B/b.txt", "C/doc.txt"]);
    view.set_flat(true);
    let a = view.position("A/doc.txt").unwrap();
    let b = view.position("B/doc.txt").unwrap();
    view.select(a, false, false);
    view.select(b, true, false);
    view.search("doc.txt", Scope::Archive);
    assert!(view.focus(0));
    let original = view.selected_names();
    assert_eq!(view.move_cursor(Move::End, 1, 8, true, false), Some(2));
    assert_eq!(view.selected_names(), original);
    let i = view.cursor().unwrap();
    assert_eq!(view.row(i).unwrap().name, "C/doc.txt");
    view.select(i, true, false);
    assert_eq!(view.selection_len(), 3);
    view.select(i, true, false);
    assert_eq!(view.selected_names(), original);
    view.context_select(0);
    assert_eq!(view.selected_names(), original);
    view.context_select(i);
    assert_eq!(view.selected_names(), ["C/doc.txt"]);
    assert!(view.locate(i));
    assert_eq!(view.selected_names(), ["C/doc.txt"]);
    assert!(view.query().is_empty());
}

#[test]
fn reversing_names_keeps_groups_implicit_parents_and_exact_ties_stable() {
    let mut b = browser(&[
        "folder2/报告-2.txt",
        "folder10/报告-10.txt",
        "文档-02.txt",
        "文档-2.txt",
        "文档-10.txt",
        "./文档-2.txt",
        "other2.txt",
        "other10.txt",
    ]);
    for flat in [false, true] {
        b.set_flat(flat);
        let original = names(&b).into_iter().map(str::to_owned).collect::<Vec<_>>();
        let first = b.position("文档-2.txt").unwrap();
        b.select(first, false, false);
        b.sort(Column::Name, true);
        assert_eq!(
            &names(&b)[..2],
            &[original[1].as_str(), original[0].as_str()]
        );
        assert_eq!(
            names(&b)[2..],
            original[2..]
                .iter()
                .rev()
                .map(String::as_str)
                .collect::<Vec<_>>()
        );
        let at = b.position("文档-2.txt").unwrap();
        assert_eq!(b.cursor(), Some(at));
        assert_eq!(b.row(at).unwrap().entry.unwrap().name, "文档-2.txt");
        assert_eq!(b.row(at + 1).unwrap().entry.unwrap().name, "./文档-2.txt");
        b.sort(Column::Name, false);
        assert_eq!(names(&b), original);
        assert_eq!(b.cursor(), Some(first));
    }
}

#[test]
fn broad_and_partial_queries_respect_scope_order_selection_and_original_snapshot() {
    let mut b = browser(&[
        "相册/照片-10.jpg",
        "相册/照片-2.jpg",
        "相册/照片-20.jpg",
        "相册/笔记.txt",
        "备份/照片-1.jpg",
    ]);
    b.enter("相册/");
    b.select(b.position("相册/照片-2.jpg").unwrap(), false, false);
    let before = b.clone();
    b.search("照片", Scope::Folder);
    assert_eq!(
        names(&b),
        ["相册/照片-10.jpg", "相册/照片-2.jpg", "相册/照片-20.jpg"]
    );
    b.search("照片-2", Scope::Folder);
    assert_eq!(names(&b), ["相册/照片-2.jpg", "相册/照片-20.jpg"]);
    b.search("照片", Scope::Archive);
    assert_eq!(b.len(), 4);
    b.sort(Column::Name, true);
    assert_eq!(b.selected_names(), ["相册/照片-2.jpg"]);
    b.search("", Scope::Folder);
    assert_eq!(
        names(&b),
        names(&before).into_iter().rev().collect::<Vec<_>>()
    );
    assert_eq!(b.selected_names(), before.selected_names());
    assert_eq!(before.query(), "");
}

#[test]
fn root_reopen_retains_nested_folds_and_other_tab_visibility() {
    let mut b = browser(&["a/b/c/item", "a/d/item", "z/last/item"]);
    let original = b.clone();
    assert!(b.toggle_tree("a/b"));
    assert!(b.toggle_tree(""));
    assert_eq!(b.tree_len(), 1);
    assert!(b.toggle_tree(""));
    assert_eq!(b.tree_position("a/b/c"), None);
    assert_eq!(b.tree_position("z/last"), Some(5));
    assert_eq!(original.tree_position("a/b/c"), Some(3));
    assert_eq!(original.tree_position("z/last"), Some(6));
    assert!(!b.toggle_tree("a/d"));
}

#[test]
fn full_search_can_sort_without_sharing_a_selection_with_its_origin() {
    let mut b = browser(&["图10.jpg", "图1.jpg", "图2.jpg"]);
    b.select(0, false, false);
    b.search("图", Scope::Archive);
    b.select(2, false, false);
    b.sort(Column::Name, true);
    assert_eq!(b.selected_names(), ["图2.jpg"]);
    assert_eq!(b.cursor(), Some(0));
    b.search("", Scope::Folder);
    assert_eq!(b.selected_names(), ["图1.jpg"]);
    assert_eq!(b.cursor(), Some(2));
    assert_eq!(names(&b), ["图2.jpg", "图10.jpg", "图1.jpg"]);
}

#[test]
fn mixed_and_sparse_name_filters_match_a_fresh_sort_for_each_ordering() {
    let entries = Arc::new(
        (0..4096)
            .map(|i| {
                let id = i * 193 % 4096;
                let prefix = match id % 3 {
                    0 => "中国图片",
                    1 => "A-still",
                    _ => "A_still",
                };
                file(&format!("{prefix}-{id}.jpg"))
            })
            .collect::<Vec<_>>(),
    );
    for flat in [false, true] {
        let mut all = Browser::new(entries.clone());
        all.set_flat(flat);
        for desc in [false, true] {
            all.sort(Column::Name, desc);
            for query in ["图", "1", "still", "403"] {
                let mut filtered = all.clone();
                filtered.search(query, Scope::Archive);
                let mut fresh = Browser::new(Arc::new(
                    entries
                        .iter()
                        .filter(|e| e.name.contains(query))
                        .cloned()
                        .collect(),
                ));
                fresh.set_flat(flat);
                fresh.sort(Column::Name, desc);
                assert_eq!(names(&filtered), names(&fresh));
            }
        }
    }
}

#[test]
fn ascii_search_preserves_unicode_expansions_and_mixed_case_substrings() {
    let mut b = browser(&[
        "相片/İtem.txt",
        "相片/票.KK",
        "相片/AX图.txt",
        "相片/ax图.txt",
    ]);
    for query in ["i", "it", "kk", "K", "AX", "aX", "xt", "相片/ax"] {
        let mut direct = b.clone();
        direct.search("", Scope::Archive);
        direct.set_flat(true);
        let expected: Vec<_> = names(&direct)
            .into_iter()
            .filter(|s| s.to_lowercase().contains(&query.to_lowercase()))
            .collect();
        b.search(query, Scope::Archive);
        let mut actual = names(&b);
        actual.sort();
        let mut expected = expected;
        expected.sort();
        assert_eq!(actual, expected, "{query}");
    }
}

#[test]
fn narrowed_search_uses_the_same_collation_as_a_direct_search() {
    // Dashes and underscores collate differently in Windows locale keys and
    // ASCII order. A directory or another size group can remain multilingual.
    let entries = Arc::new(vec![
        file("Qx_a2.txt"),
        file("Qx-a2.txt"),
        file("Qx-a10.txt"),
        file("Q中文.txt"),
        Entry {
            size: 42,
            ..file("Qx中文.log")
        },
        directory("Qx_a/"),
        directory("Qx-a/"),
        directory("Q中文/"),
        file("other.pdf"),
    ]);
    for flat in [false, true] {
        for scope in [Scope::Archive, Scope::Folder] {
            for column in [Column::Name, Column::Size, Column::Type, Column::Modified] {
                for descending in [false, true] {
                    let mut direct = Browser::new(entries.clone());
                    direct.set_flat(flat);
                    direct.sort(column, descending);
                    let selected = direct.position("Qx-a2.txt").unwrap();
                    direct.select(selected, false, false);
                    let mut typed = direct.clone();
                    direct.search("Qx", scope);
                    typed.search("q", scope);
                    typed.search("Qx", scope);
                    assert_eq!(
                        names(&typed),
                        names(&direct),
                        "{scope:?} {column:?} {flat} {descending}"
                    );
                    assert_eq!(typed.selected_names(), ["Qx-a2.txt"]);
                    assert_eq!(typed.cursor(), typed.position("Qx-a2.txt"));
                    typed.search("", Scope::Folder);
                    assert_eq!(typed.cursor(), Some(selected));
                    assert_eq!(typed.anchor(), Some(selected));
                }
            }
        }
    }
}

#[test]
fn narrowed_search_over_a_large_mixed_listing_restores_the_unfiltered_selection() {
    let entries = Arc::new(
        (0..100_000)
            .map(|i| {
                let prefix = match i % 4 {
                    0 => "照片",
                    1 => "Qx_",
                    2 => "Qx-",
                    _ => "Q中文",
                };
                file(&format!("{prefix}{i:05}.png"))
            })
            .collect::<Vec<_>>(),
    );
    let mut typed = Browser::new(entries);
    typed.set_flat(true);
    let cursor = typed.position("Qx-00002.png").unwrap();
    typed.select(cursor, false, false);
    let mut direct = typed.clone();
    direct.search("qx", Scope::Archive);
    typed.search("q", Scope::Archive);
    assert_eq!(typed.len(), 75_000);
    typed.search("qx", Scope::Archive);
    assert_eq!(typed.len(), 50_000);
    assert_eq!(typed.len(), direct.len());
    for i in 0..typed.len() {
        assert_eq!(
            typed.row(i).unwrap().name,
            direct.row(i).unwrap().name,
            "row {i}"
        );
    }
    assert_eq!(typed.cursor(), typed.position("Qx-00002.png"));
    typed.search("", Scope::Archive);
    assert_eq!(typed.len(), 100_000);
    assert_eq!(typed.cursor(), Some(cursor));
    assert_eq!(typed.selected_names(), ["Qx-00002.png"]);
}

#[test]
fn an_impact_list_includes_implied_descendants_and_ignores_prefix_siblings() {
    let mut b = Browser::new(Arc::new(vec![
        file("资料/里面/报告.txt"),
        directory("资料/空目录/"),
        file("资料/另外.txt"),
        file("资料集/保留.txt"),
        file("保留.txt"),
    ]));
    assert!(b.selection_impact().is_err());
    b.select(b.position("资料/").unwrap(), false, false);
    let impact = b.selection_impact().unwrap();
    assert_eq!(impact.summary(), b.summary());
    assert_eq!(impact.summary().files, 2);
    assert_eq!(impact.summary().directories, 1);
    assert_eq!(impact.len(), 5);
    let mut rows: Vec<_> = (0..impact.len())
        .map(|i| impact.row(i).unwrap().name)
        .collect();
    rows.sort();
    let mut expected = [
        "资料/",
        "资料/里面/",
        "资料/里面/报告.txt",
        "资料/空目录/",
        "资料/另外.txt",
    ];
    expected.sort();
    assert_eq!(rows, expected);
    b.refresh(Arc::new(vec![file("重开.txt")]));
    assert_eq!(impact.row(0).unwrap().name, "资料/");
    assert!(impact.row(5).is_none());
}

#[test]
fn impact_rejects_ambiguous_names_and_counts_a_selection_overlap_once() {
    let mut repeated = browser(&["same", "same"]);
    repeated.select_all();
    assert!(repeated.selection_impact().is_err());
    let mut b = browser(&["a/one", "a/two", "b/keep"]);
    b.set_flat(true);
    b.select(b.position("a/").unwrap(), false, false);
    b.select(b.position("a/one").unwrap(), true, false);
    let impact = b.selection_impact().unwrap();
    assert_eq!(impact.summary().files, 2);
    assert_eq!(impact.len(), 3);
    assert_eq!(impact.summary().bytes, 24);
}

#[test]
fn rendered_member_ids_survive_selection_but_follow_the_member_after_reordering() {
    let mut b = browser(&["a/doc.txt", "b/doc.txt", "a.txt", "b.txt"]);
    let (folder, first) = b.row_with_id(0).unwrap();
    assert_eq!(first.name, "a/");
    let (file, first) = b.row_with_id(2).unwrap();
    assert_eq!(first.name, "a.txt");
    assert_ne!(folder, file);
    b.select(0, false, false);
    b.select(2, true, false);
    assert_eq!(b.row_with_id(0).unwrap().0, folder);
    assert_eq!(b.row_with_id(2).unwrap().0, file);
    b.sort(Column::Name, true);
    assert_eq!(b.row_with_id(1).unwrap().0, folder);
    assert_eq!(b.row_with_id(3).unwrap().0, file);
    assert_ne!(b.row_with_id(0).unwrap().0, folder);
    assert!(b.row_with_id(4).is_none());
}

#[test]
fn preordered_serial_folders_agree_with_a_full_sort_after_filter_and_reversal() {
    let mut b = browser(&[
        "items/资料-012/a",
        "items/资料-001/b",
        "items/资料-100/c",
        "items/x.txt",
        "items/资料-002/d",
        "items/A.txt",
    ]);
    assert!(b.enter("items/"));
    assert_eq!(
        names(&b),
        [
            "items/资料-001/",
            "items/资料-002/",
            "items/资料-012/",
            "items/资料-100/",
            "items/A.txt",
            "items/x.txt"
        ]
    );
    b.search("资料-0", Scope::Folder);
    b.search("", Scope::Folder);
    let saved = b.clone();
    b.sort(Column::Modified, true);
    b.sort(Column::Name, false);
    assert_eq!(names(&saved), names(&b));
    b.sort(Column::Name, true);
    assert!(b.up());
    assert!(b.enter("items/"));
    assert_eq!(b.row(0).unwrap().name, "items/资料-100/");
    assert_eq!(b.row(3).unwrap().name, "items/资料-001/");
    assert_eq!(b.row(5).unwrap().name, "items/A.txt");
}

#[test]
fn visible_tree_uses_the_same_name_order_as_the_list_without_weakening_exact_lookup() {
    let paths = [
        "海报/子项.txt",
        "历史版本/测试/a",
        "alpha/Zed/b",
        "alpha/alpha/a",
        "ALPHA/第二层/a",
        "Zed/子项",
        "分组/海报/a",
        "分组/历史版本/b",
        "A.txt",
        "b.txt",
    ];
    let mut b = browser(&paths);
    let folders = |b: &Browser| {
        (0..b.len())
            .map(|i| b.row(i).unwrap())
            .take_while(|r| r.is_dir)
            .map(|r| r.name.to_string())
            .collect::<Vec<_>>()
    };
    let root = folders(&b);
    assert_eq!(root.len(), 6);
    for (i, path) in root.iter().enumerate() {
        let pos = b.tree_position(path).unwrap();
        let row = b.tree_row(pos).unwrap();
        assert_eq!(row.path, path);
        assert_eq!((row.position, row.siblings), (i + 1, 6));
    }
    let mut direct = b.clone();
    // A complete re-sort does not rely on the prefix built for the tree.
    direct.sort(Column::Size, true);
    direct.sort(Column::Name, false);
    assert_eq!(names(&direct), names(&b));
    assert!(b.tree_position("Alpha/").is_none());
    assert!(!b.enter("Alpha/"));
    assert!(b.enter("alpha/"));
    assert_eq!(names(&b), ["alpha/alpha/", "alpha/Zed/"]);
    assert!(b.enter("ALPHA/"));
    assert_eq!(names(&b), ["ALPHA/第二层/"]);
    assert!(b.back());
    assert_eq!(names(&b), ["alpha/alpha/", "alpha/Zed/"]);
    assert!(b.enter("分组/"));
    let ascending = folders(&b);
    for (i, path) in ascending.iter().enumerate() {
        let row = b.tree_row(b.tree_position(path).unwrap()).unwrap();
        assert_eq!(row.position, i + 1);
    }
    b.sort(Column::Name, true);
    assert!(b.up());
    assert_eq!(folders(&b), root.into_iter().rev().collect::<Vec<_>>());
    assert!(b.toggle_tree("分组/"));
    assert!(b.tree_position("分组/海报/").is_none());
    assert!(b.enter("分组/海报/"));
    assert_eq!(names(&b), ["分组/海报/a"]);
    assert!(b.tree_position("分组/海报/").is_some());
    assert!(b.up());
    assert_eq!(folders(&b), ascending.into_iter().rev().collect::<Vec<_>>());
    b.search("海报", Scope::Archive);
    assert!(b.len() >= 4);
    b.search("", Scope::Archive);
    assert_eq!(b.len(), 2);
    b.set_flat(true);
    assert_eq!(b.len(), 4);
    b.set_flat(false);
    assert_eq!(b.len(), 2);
}
