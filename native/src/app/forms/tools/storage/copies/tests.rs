use super::{List, RetainedView, chosen};
use crate::app::forms::tools::storage::external_path;

fn copy(id: &str, label: &str) -> RetainedView {
    RetainedView {
        path: format!(r"C:\edited\{id}\report.txt"),
        label: label.into(),
        nested: false,
        selection: format!("token-{id}"),
        readable: true,
        modified_ms: Some(1_710_000_000_000),
        bytes: Some(42),
    }
}

#[test]
fn same_origin_versions_keep_their_identity_from_the_row_to_the_save_sheet() {
    let origin = r"C:\files\outside.zip › inner.zip › report.txt";
    let list = List::new(vec![
        copy("b", origin),
        copy(
            "other",
            r"C:\elsewhere\outside.zip › inner.zip › report.txt",
        ),
        copy("a", origin),
    ]);
    let time = qing_model::display_timestamp_millis(1_710_000_000_000).unwrap();
    assert_eq!(list.selected, Some(0));
    assert!(list.rows[0].0.starts_with("副本 2"));
    assert!(!list.rows[1].0.contains("副本"));
    assert!(list.rows[2].0.starts_with("副本 1"));
    for (index, token) in [(0, "token-b"), (2, "token-a")] {
        let (id, filename, version) = chosen(&list.choices, &list.rows, index).unwrap();
        assert_eq!(id, token);
        assert_eq!(filename, "report.txt");
        assert_eq!(version, list.rows[index].0);
        assert!(version.contains(&time) && version.contains("42 B"));
        assert!(version.ends_with(origin));
    }
    assert!(chosen(&list.choices, &list.rows, 3).is_err());
    assert!(chosen(&list.choices, &[], 0).is_err());
}

#[test]
fn unavailable_copies_keep_their_location_but_do_not_steal_the_default() {
    let unavailable = || RetainedView {
        readable: false,
        modified_ms: None,
        bytes: None,
        ..copy("busy", "暂时无法读取 · plain.zip › report.txt")
    };
    let list = List::new(vec![unavailable(), copy("ok", "plain.zip › report.txt")]);
    assert_eq!(list.selected, Some(1));
    assert!(list.rows[0].0.starts_with("暂时无法读取"));
    assert!(list.rows[0].0.contains("大小未知"));
    assert!(list.rows[1].0.starts_with("副本 1"));
    assert!(chosen(&list.choices, &list.rows, 0).is_err());
    assert_eq!(
        external_path(&list.choices, Some(0)),
        Some(r"C:\edited\busy\report.txt")
    );
    let all_busy = List::new(vec![unavailable()]);
    assert_eq!(all_busy.selected, None);
    assert!(chosen(&all_busy.choices, &all_busy.rows, 0).is_err());
}

#[test]
fn nested_versions_never_display_the_private_workspace_or_offer_to_reveal_it() {
    let origin = "outer.zip › 资料/inner.zip";
    let item = RetainedView {
        path: r"C:\private\qing-zip-member-123\资料\inner.zip".into(),
        nested: true,
        bytes: Some(0),
        ..copy("nested", origin)
    };
    let list = List::new(vec![item]);
    assert!(list.nested);
    assert_eq!(external_path(&list.choices, list.selected), None);
    assert!(list.choices[0]["path"].is_null());
    let (id, filename, version) = chosen(&list.choices, &list.rows, 0).unwrap();
    assert_eq!(id, "token-nested");
    assert_eq!(filename, "inner.zip");
    assert!(version.ends_with(origin) && version.contains("0 B"));
    assert!(list.rows[0].1.contains("内层归档副本"));
    assert!(!version.contains("private") && !list.rows[0].1.contains("private"));
}
