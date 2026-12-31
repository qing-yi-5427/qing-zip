use super::{
    Action, CheckError, Form, FormType, Kind, Part, State, UpdateInfo, begin_check, finish_check,
    notes,
};
use crate::app::forms::{Palette, Scheme, WindowAppearance};

fn sheet(id: u64) -> Form {
    let theme = Palette::resolve(Scheme::Light, WindowAppearance::Light);
    Form::new(id, None, theme, FormType::Tool("updates"), "检查更新", "")
}

fn reply(state: State, notes: &str) -> UpdateInfo {
    UpdateInfo {
        current: qing_zip::VERSION.into(),
        latest: match state {
            State::Update => "999.0.0",
            State::Current => qing_zip::VERSION,
            State::Ahead => "0.0.1",
        }
        .into(),
        state,
        notes: notes.into(),
    }
}

fn contains(form: &Form, needle: &str) -> bool {
    form.lines.iter().any(|line| match &line.part {
        Part::Text(text)
        | Part::Note(text)
        | Part::Outcome(_, text)
        | Part::Warning(text)
        | Part::Section(text)
        | Part::Pair(_, text) => text.contains(needle),
        _ => false,
    })
}

fn shortcut(form: &Form, command: Action, label: &str) -> bool {
    form.lines.iter().any(|line| match &line.part {
        Part::Buttons(items) => items.iter().any(|(a, l, _)| a == &command && l == label),
        _ => false,
    })
}

#[test]
fn isolated_sheet_has_no_request_or_browser_control() {
    let mut f = sheet(1);
    let mut pending = None;
    assert!(!begin_check(&mut f, &mut pending, true));
    assert!(pending.is_none() && !f.busy);
    assert!(contains(&f, qing_zip::VERSION));
    assert!(contains(&f, "隔离模式不连接网络"));
    assert!(
        !f.lines
            .iter()
            .any(|line| matches!(line.part, Part::Button(..) | Part::Buttons(_)))
    );
}

#[test]
fn duplicate_gestures_and_reopening_share_the_inflight_request() {
    let mut pending = None;
    let mut first = sheet(7);
    let mut reopened = sheet(8);
    assert!(begin_check(&mut first, &mut pending, false));
    assert!(shortcut(&first, Action::Dialog("homepage"), "项目主页"));
    assert!(!shortcut(&first, Action::CheckUpdate, "重试"));
    assert!(!begin_check(&mut first, &mut pending, false));
    assert!(!begin_check(&mut reopened, &mut pending, false));
    assert_eq!(pending, Some(8));
    finish_check(
        Some(&mut reopened),
        &mut pending,
        Ok(reply(State::Current, "")),
    );
    assert!(!reopened.busy && pending.is_none());
    assert!(contains(&reopened, "已是最新正式版"));
    assert!(contains(&reopened, super::PRIVACY));
    assert!(!contains(&first, "已是最新正式版"));
    assert!(begin_check(&mut reopened, &mut pending, false));
    assert!(!contains(&reopened, "已是最新正式版"));
}

#[test]
fn dismissed_or_covered_sheet_cannot_overwrite_another_dialog() {
    let mut pending = None;
    let mut old = sheet(14);
    assert!(begin_check(&mut old, &mut pending, false));
    let mut other = sheet(15);
    other.kind = FormType::Message;
    other.text("保留原文");
    finish_check(Some(&mut other), &mut pending, Err(CheckError::Network));
    assert!(pending.is_none());
    assert!(contains(&other, "保留原文"));
    assert_eq!(other.lines.len(), 1);
    assert!(begin_check(&mut old, &mut pending, false));
    other.parent = Some(Box::new(old));
    finish_check(Some(&mut other), &mut pending, Err(CheckError::Timeout));
    assert!(pending.is_none());
    assert!(contains(other.parent.as_ref().unwrap(), "超时"));
    assert_eq!(other.lines.len(), 1);
    let mut closed = sheet(16);
    assert!(begin_check(&mut closed, &mut pending, false));
    finish_check(None, &mut pending, Ok(reply(State::Update, "")));
    assert!(pending.is_none());
}

#[test]
fn every_failure_can_retry_in_place_and_keeps_fixed_alternatives() {
    let mut f = sheet(1);
    let mut pending = None;
    for (error, message) in [
        (CheckError::Busy, "进行"),
        (CheckError::Network, "检查网络"),
        (CheckError::Timeout, "超时"),
        (CheckError::RateLimit, "限制"),
        (CheckError::InvalidResponse, "未能确认"),
        (CheckError::Unavailable, "暂时无法提供"),
    ] {
        assert!(begin_check(&mut f, &mut pending, false));
        assert!(!shortcut(&f, Action::CheckUpdate, "重试"));
        finish_check(Some(&mut f), &mut pending, Err(error));
        assert!(!f.busy && pending.is_none() && contains(&f, message));
        assert!(contains(&f, super::PRIVACY));
        assert!(shortcut(&f, Action::CheckUpdate, "重试"));
        assert!(shortcut(&f, Action::Dialog("homepage"), "项目主页"));
        assert!(shortcut(&f, Action::Dialog("releases"), "查看发布页"));
        assert!(f.parent.is_none());
    }
}

#[test]
fn current_and_ahead_do_not_promote_a_download_or_show_older_notes() {
    for (state, words) in [(State::Current, "已是最新"), (State::Ahead, "无需降级")] {
        let mut f = sheet(4);
        let mut pending = None;
        assert!(begin_check(&mut f, &mut pending, false));
        finish_check(Some(&mut f), &mut pending, Ok(reply(state, "旧说明")));
        assert!(contains(&f, words));
        assert!(contains(&f, super::PRIVACY));
        assert!(!contains(&f, "旧说明"));
        assert!(
            !f.lines
                .iter()
                .any(|line| matches!(line.part, Part::Button(..)))
        );
        assert!(shortcut(&f, Action::CheckUpdate, "重新检查"));
        assert!(shortcut(&f, Action::Dialog("releases"), "查看发布页"));
    }
}

#[test]
fn only_a_new_version_offers_download_options_and_inert_notes() {
    let mut f = sheet(1);
    let mut pending = None;
    let raw = "### 改进\r\n- **压缩** [详情](https://example.invalid/)\n![图](file:///unused)\n<img src=x>";
    for notes in [raw, ""] {
        assert!(begin_check(&mut f, &mut pending, false));
        finish_check(Some(&mut f), &mut pending, Ok(reply(State::Update, notes)));
        assert!(f.lines.iter().any(|line| matches!(
            &line.part,
            Part::Button(Action::Dialog("releases"), _, "pop", Kind::Primary)
        )));
        assert!(shortcut(&f, Action::CheckUpdate, "重新检查"));
        assert!(contains(&f, super::PRIVACY));
        if notes.is_empty() {
            assert!(contains(&f, "请在发布页查看更新说明"));
            assert!(!contains(&f, "压缩"));
        } else {
            assert!(contains(&f, "改进\n• 压缩 详情\n图\n<img src=x>"));
            assert!(!contains(&f, "example.invalid") && !contains(&f, "file:///"));
        }
    }
    assert_eq!(
        notes::plain("## 标题\n- 注意\u{202e}\0事项\n未完成 [标签]("),
        "标题\n• 注意事项\n未完成 [标签]("
    );
}
