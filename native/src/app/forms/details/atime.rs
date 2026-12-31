//! One archive's access-time exceptions, never a replacement for its result.
use super::{Form, caption, dispatch::outcome::AtimeWarning};

impl Form {
    pub(in crate::app::forms) fn show_input_time_warning(&mut self, warning: &AtimeWarning) {
        self.warn(caption(&warning.summary));
        let reasons = |f: &mut Self| {
            for (source, reason) in &warning.reasons {
                if source.is_empty() {
                    f.note(*reason);
                } else {
                    f.note(format!("{reason}  ·  {}", caption(source)));
                }
            }
        };
        if warning.reasons.len() > 2 {
            let label = format!("查看访问时间保护详情（{} 条）", warning.reasons.len());
            self.check("atime-details", label, false);
            self.show_when("atime-details", reasons);
        } else {
            reasons(self);
        }
        if warning.omitted > 0 {
            self.note(format!("另有 {} 条保护记录未列出。", warning.omitted));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AtimeWarning, Form};
    use crate::app::forms::{FormType, Palette, Part, Scheme, WindowAppearance};
    use serde_json::json;

    fn sheet(kind: FormType) -> Form {
        let theme = Palette::resolve(Scheme::Light, WindowAppearance::Light);
        Form::new(1, None, theme, kind, "压缩结果", "")
    }

    fn visible_notes(f: &Form) -> Vec<&str> {
        f.lines
            .iter()
            .filter(|line| f.visible(line))
            .filter_map(|line| match &line.part {
                Part::Note(note) => Some(note.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn single_archive_keeps_the_result_and_explains_access_failures_inline() {
        let mut f = sheet(FormType::Job(1));
        f.text("新建压缩包已通过完整性检查。");
        let report = json!({"input_atime":{"unavailable_handles":1,"warnings":[
            {"source":"notes\nname.txt","phase":"enhanced_open"}
        ]}});
        f.show_input_time_warning(&AtimeWarning::from_report(&report).unwrap());
        assert!(matches!(&f.lines[0].part, Part::Text(s) if s.contains("通过完整性检查")));
        assert!(matches!(&f.lines[1].part, Part::Warning(_)));
        assert_eq!(
            visible_notes(&f),
            ["无法取得所需的文件权限  ·  notes�name.txt"]
        );
        assert!(!f.flags.contains_key("atime-details"));
    }

    #[test]
    fn selected_archive_collapses_long_lists_without_hiding_the_omitted_count() {
        let mut f = sheet(FormType::Message);
        let report = json!({"input_atime":{"unavailable_handles":5,"omitted_warnings":2,
            "warnings":[{"source":"one"},{"source":"two"},{"source":"three"}]}});
        f.show_input_time_warning(&AtimeWarning::from_report(&report).unwrap());
        assert_eq!(visible_notes(&f), ["另有 2 条保护记录未列出。"]);
        f.flags.insert("atime-details", true);
        let notes = visible_notes(&f);
        assert_eq!(notes.len(), 4);
        assert!(notes[0].ends_with("one"));
        assert!(notes[2].ends_with("three"));
    }
}
