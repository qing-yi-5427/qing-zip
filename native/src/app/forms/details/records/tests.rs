use super::{
    Action, Arc, Form, FormType, Palette, Part, RecordRows, Records, RowText, Scheme, Value,
    WindowAppearance, attach, continuation, historical, recovery, reports, summary,
};
use serde_json::json;

fn draft(kind: FormType) -> Form {
    let theme = Palette::resolve(Scheme::Light, WindowAppearance::Light);
    Form::new(7, None, theme, kind, "深度解压", "")
}

fn action(form: &Form) -> bool {
    form.lines
        .iter()
        .any(|line| matches!(&line.part, Part::Button(Action::Dialog("deep-records"), ..)))
}

fn copied(form: &Form) -> String {
    let (mut text, pending_at) = reports::plain(form);
    let records = form.extraction_receipt.as_ref().unwrap();
    RecordRows::new(records.source()).append_to(&mut text, pending_at);
    text
}

#[test]
fn pending_selection_stays_independent_from_a_long_output_table() {
    let outputs = (0..15)
        .map(|n| format!(r"G:\result\{n}"))
        .collect::<Vec<_>>();
    let receipt = Arc::new(json!({
        "pending": [
            {"node":7,"name":"同名.zip","source":"左 → 同名.zip","reason":"深度限制"},
            {"node":3,"name":"同名.zip","source":"右 → 同名.zip","reason":"文件数限制"}
        ],
        "retained_archives":["左 → 同名.zip"],
        "retained_root_indices":[],
        "retained_matching_files":["part.002"],
        "protected_archives":["容器.epub"],
        "outputs": outputs
    }));
    let mut parent = draft(FormType::Job(9));
    parent.section("继续深度解压");
    parent.table_with(
        receipt["pending"]
            .as_array()
            .unwrap()
            .iter()
            .map(continuation::pending_row)
            .collect(),
        RowText::Report,
    );
    parent.selected = Some(1);
    attach(&mut parent, &receipt, true);
    parent.pair("最大深度", "4");
    assert!(action(&parent));
    assert_eq!(parent.table_len(), 2);
    assert!(parent.table_row(2).is_none());
    let mut child = draft(FormType::DeepRecords(None));
    attach(&mut child, &receipt, false);
    assert!(!action(&child));
    assert_eq!(child.table_len(), 18);
    child.selected = Some(17);
    assert_eq!(child.table_row(17).unwrap().1, r"G:\result\14");
    assert!(child.index().is_err());
    assert_eq!(receipt["pending"][parent.index().unwrap()]["node"], 3);
    assert_eq!(parent.table_row(1).unwrap().1, "文件数限制\n右 → 同名.zip");
    let mut expected = concat!(
        "深度解压\r\n继续深度解压",
        "\r\n同名.zip\r\n深度限制\r\n左 → 同名.zip",
        "\r\n同名.zip\r\n文件数限制\r\n右 → 同名.zip",
        "\r\n最大深度    4",
        "\r\n保留内包    左 → 同名.zip\r\n左 → 同名.zip",
        "\r\n同名保留    part.002\r\npart.002",
        "\r\n保持完整    容器.epub\r\n容器.epub"
    )
    .to_owned();
    for (i, path) in outputs.iter().enumerate() {
        expected.push_str(&format!("\r\n输出    {i}\r\n{path}"));
    }
    assert_eq!(copied(&parent), expected);
}

#[test]
fn a_single_pending_node_is_copied_once_without_an_empty_button() {
    let receipt = Arc::new(json!({"pending":[{"node":4,"name":"a.zip"}]}));
    let mut parent = draft(FormType::Job(8));
    parent.pair("待处理", "a.zip");
    parent.note("限制\n父包 → a.zip");
    parent.rows = vec![("a.zip".into(), "限制\n父包 → a.zip".into())];
    parent.selected = Some(0);
    attach(&mut parent, &receipt, true);
    assert!(!action(&parent));
    assert_eq!(parent.index(), Ok(0));
    assert_eq!(
        copied(&parent),
        "深度解压\r\n待处理    a.zip\r\n限制\n父包 → a.zip"
    );
}

#[test]
fn ordinary_conflicts_follow_other_outputs_without_dropping_or_repeating_paths() {
    let receipt = Arc::new(json!({
        "outputs": [r"G:\ok"],
        "skipped_paths":[r"G:\old.txt"],
        "skipped_members":["dir/old.txt"],
        "renamed_paths":[{"from":r"G:\a.txt","to":r"G:\a (2).txt"}]
    }));
    let mut sheet = draft(FormType::Job(1));
    attach(&mut sheet, &receipt, false);
    assert_eq!(sheet.table_len(), 3);
    assert_eq!(sheet.table_row(1).unwrap().0, "跳过条目    old.txt");
    assert_eq!(sheet.table_row(2).unwrap().0, "保留两份    a (2).txt");
    assert!(sheet.table_row(3).is_none());
    assert_eq!(
        copied(&sheet),
        concat!(
            "深度解压\r\n输出    ok\r\nG:\\ok",
            "\r\n跳过条目    old.txt\r\nG:\\old.txt\r\n包内    dir/old.txt",
            "\r\n保留两份    a (2).txt\r\nG:\\a (2).txt\r\n原目标    G:\\a.txt"
        )
    );
}

#[test]
fn retained_labels_come_from_receipt_positions_even_if_a_name_contains_an_arrow() {
    let root = r"G:\父 → 子.zip";
    let member = format!("{root} → 子.zip");
    let receipt = Arc::new(json!({
        "retained_archives": [root, member, "third.zip"],
        "retained_root_indices": [0, 2]
    }));
    let mut sheet = draft(FormType::Job(8));
    attach(&mut sheet, &receipt, false);
    let copy = copied(&sheet);
    for (index, label) in ["保留原包", "保留内包", "保留原包"].into_iter().enumerate() {
        let (name, location) = sheet.table_row(index).unwrap();
        assert!(name.starts_with(label));
        assert!(copy.contains(&format!("{name}\r\n{location}")));
    }
    let legacy = json!({"retained_archives": [root, member]});
    let rows = RecordRows::new(&legacy);
    for index in 0..2 {
        assert!(rows.row(index).unwrap().0.starts_with("保留压缩包"));
    }
}

#[test]
fn superseded_summary_preserves_evidence_without_copying_resume_instructions() {
    let mut report = json!({
        "session_closed": true, "deep_session": 9,
        "pending": [{"node": 7, "name": "同名.zip", "reason": "深度限制",
                     "source": "左 → 同名.zip"}], "summary": "排查后重新保存。",
        "pause_reason": "已取消", "recovery_registration_failed": true
    });
    let mut sheet = draft(FormType::Job(9));
    summary(&mut sheet, &report, historical("deep-resume", &report));
    let (text, _) = reports::plain(&sheet);
    assert!(text.contains("此任务已续接"));
    assert!(text.contains("当时待处理    1 项"));
    assert!(text.contains("当时未能登记恢复副本。"));
    assert!(text.contains("当时中断原因    已取消"));
    assert!(!text.contains("重新保存"));
    attach(&mut sheet, &Arc::new(report.clone()), false);
    assert_eq!(sheet.table_len(), 1);
    let (name, detail) = sheet.table_row(0).unwrap();
    assert_eq!(name, "当时待处理    左 → 同名.zip");
    assert_eq!(detail, "当时的原因    深度限制\n左 → 同名.zip");
    let copy = copied(&sheet);
    assert!(copy.contains(&format!(
        "{name}\r\n当时的原因    深度限制\r\n左 → 同名.zip"
    )));
    assert_eq!(copy.matches("深度限制").count(), 1);

    report["summary"] = json!("原压缩包和恢复目录已保留。");
    let mut ended = draft(FormType::Job(10));
    summary(&mut ended, &report, historical("deep-discard", &report));
    assert!(
        reports::plain(&ended)
            .0
            .contains("原压缩包和恢复目录已保留。")
    );
    assert!(!historical("deep-resume", &json!({"finished": false})));
}

#[test]
fn superseded_job_loses_live_location_and_inflight_copy_authority() {
    let path = r"G:\recovery";
    let mut receipt = Arc::new(json!({"deep_session":5,"finished":false,"recovery_path":path}));
    let mut form = draft(FormType::Job(8));
    attach(&mut form, &receipt, true);
    assert!(Records::current(&form, &receipt));
    assert_eq!(recovery("deep-extract", &receipt), Some((path, true)));
    Arc::make_mut(&mut receipt)["session_closed"] = Value::Bool(true);
    assert!(!Records::current(&form, &receipt));
    for operation in ["deep-extract", "deep-resume"] {
        assert_eq!(recovery(operation, &receipt), Some((path, false)));
    }
    assert_eq!(recovery("deep-discard", &receipt), Some((path, true)));
    assert_eq!(recovery("deep-discard", &json!({"recovery_path":""})), None);
}
