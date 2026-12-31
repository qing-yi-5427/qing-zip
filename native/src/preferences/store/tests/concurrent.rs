use super::*;
use qing_model::{Column, columns};

#[test]
fn stale_layouts_merge_width_visibility_and_order_by_column_id() {
    for reorder_first in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let (first, mut a) = open(tmp.path(), false);
        let (second, mut b) = open(tmp.path(), false);
        let mut custom = columns(&a.columns);
        custom[0].width = 362;
        let mut comment = custom.pop().unwrap();
        assert_eq!(comment.id, Column::Comment);
        comment.visible = true;
        custom.insert(1, comment);
        a.columns = serde_json::to_value(&custom).unwrap();
        a.fit_columns = false;

        let mut resize = columns(&b.columns);
        for spec in &mut resize {
            match spec.id {
                Column::Comment => spec.width = 255,
                Column::Size => spec.visible = false,
                _ => (),
            }
        }
        b.columns = serde_json::to_value(resize).unwrap();
        if reorder_first {
            first.save(&a);
            drop(first);
            second.save(&b);
            drop(second);
        } else {
            second.save(&b);
            drop(second);
            first.save(&a);
            drop(first);
        }
        let (_, saved) = open(tmp.path(), false);
        custom[1].width = 255;
        custom
            .iter_mut()
            .find(|s| s.id == Column::Size)
            .unwrap()
            .visible = false;
        assert_eq!(columns(&saved.columns), custom);
        assert!(!saved.fit_columns);
    }
}

#[test]
fn malformed_settings_after_startup_never_echo_values_to_any_consumer() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, mut p) = open(tmp.path(), false);
    let shared = store.shared().unwrap();
    let raw = r#"{"schema":1,"preferences":{"theme":"fixture-private-value"}}"#;
    fs::create_dir_all(shared.path.parent().unwrap()).unwrap();
    fs::write(&shared.path, raw).unwrap();
    p.tree = false;
    store.save(&p);
    let errors = store.errors.clone();
    drop(store);
    for error in [
        errors.try_recv().unwrap(),
        shared.compression().err().unwrap(),
        shared.edit(insert(preset("新预设", 4))).err().unwrap(),
        shared.save_editor("", "fixture.exe").unwrap_err(),
    ] {
        assert!(!error.contains("fixture-private-value"));
        assert!(error.contains("配置格式有误（第 1 行"), "{error}");
    }
    assert_eq!(fs::read_to_string(shared.path).unwrap(), raw);
}
