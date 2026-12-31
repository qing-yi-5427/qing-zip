//! Expose the full selected record to UI Automation. Under the row, print
//! only information that is actually hidden by the two-line presentation.
use super::*;

pub(super) fn detail(
    form: &Form,
    text: RowText,
    width: f32,
    w: &Window,
) -> Option<(String, String)> {
    let (name, detail) = form.table_row(form.selected?)?;
    if text.path_label(&form.kind) {
        let limit = row_width(width);
        let name = caption(&name);
        let first = caption(text.subtitle(&detail));
        let clipped_name = file_label::measure(name.clone().into(), 13., w) > limit;
        let clipped_line = if Path::new(&first).is_absolute() {
            display_path(first.clone().into(), limit, w).as_ref() != first
                || file_label::measure(first.into(), 12., w) > limit
        } else {
            file_label::measure(first.into(), 12., w) > limit
        };
        let expanded = text.expanded(&detail);
        let visible = missing(&name, &expanded, clipped_name, clipped_line);
        return Some((format!("{name}\n{expanded}"), visible));
    }

    // The other row types have distinct label areas and controls.
    let text_width = width - if form.impact.is_some() { 105. } else { 74. };
    let clipped = |s: &str| {
        s.contains('\n')
            || s.chars()
                .take(256)
                .map(|c| if c.is_ascii() { 7.0 } else { 13.0 })
                .sum::<f32>()
                > text_width
    };
    let folder = matches!(form.kind, FormType::Folders(_));
    let show = if matches!(form.kind, FormType::Maintenance("codepage")) {
        form.name_display(&detail, width, w).as_ref() != detail.as_ref()
    } else {
        clipped(&name) || (!folder && clipped(&detail))
    };
    show.then(|| {
        let full = if folder || form.impact.is_some() {
            caption(&detail)
        } else {
            format!("{}\n{}", caption(&name), text.expanded(&detail))
        };
        (full.clone(), full)
    })
}

fn missing(name: &str, detail: &str, title_hidden: bool, line_hidden: bool) -> String {
    let remainder = if line_hidden {
        detail
    } else {
        detail.split_once('\n').map_or("", |(_, rest)| rest)
    };
    match (title_hidden, remainder.is_empty()) {
        (true, false) => format!("{name}\n{remainder}"),
        (true, true) => name.to_owned(),
        (false, _) => remainder.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::missing;
    #[test]
    fn show_only_the_hidden_fields_of_a_pending_or_retained_entry() {
        assert_eq!(
            missing("inner.zip", "limit\nsource", false, false),
            "source"
        );
        assert_eq!(
            missing("inner.zip", "limit\nsource", false, true),
            "limit\nsource"
        );
        assert_eq!(missing("file", "path", false, false), "");
        assert_eq!(missing("file", "path", false, true), "path");
        assert_eq!(missing("file", "path", true, false), "file");
        assert_eq!(missing("file", "path", true, true), "file\npath");
    }
}
