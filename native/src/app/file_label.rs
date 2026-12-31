//! Use actual glyph advances to keep a file extension visible in a single
//! line. Accessibility, expanded details and operations retain the full name.
use gpui::{FontWeight, Pixels, SharedString, Window, px};
use unicode_segmentation::UnicodeSegmentation;

// An extension may include non-ASCII text but never a directory boundary.
fn split_suffix(value: &str) -> (&str, &str) {
    let Some((stem, ext)) = value.rsplit_once('.') else {
        return (value, "");
    };
    if stem.is_empty()
        || stem.ends_with(['/', '\\'])
        || ext.is_empty()
        || ext.contains(['/', '\\'])
        || ext.chars().take(13).count() > 12
    {
        return (value, "");
    }
    value.split_at(stem.len())
}

fn cut(stem: &str, at: usize) -> &str {
    let end = stem
        .grapheme_indices(true)
        .map(|(i, g)| i + g.len())
        .take_while(|&i| i <= at)
        .last()
        .unwrap_or(0);
    &stem[..end]
}

pub(super) fn display_name(value: &str, width: Pixels, w: &Window) -> SharedString {
    fit(value, width, 13., FontWeight::NORMAL, w)
}

pub(super) fn heading(value: &str, width: Pixels, size: f32, w: &Window) -> SharedString {
    fit(value, width, size, FontWeight::SEMIBOLD, w)
}

pub(super) fn measure(text: SharedString, size: f32, w: &Window) -> Pixels {
    let mut run = w.text_style().to_run(text.len());
    run.font = gpui::font("Microsoft YaHei UI");
    w.text_system()
        .shape_line(text, px(size), &[run], None)
        .width
}

pub(super) fn small_label(value: &str, width: Pixels, w: &Window) -> SharedString {
    fit(value, width, 12., FontWeight::NORMAL, w)
}

fn fit(value: &str, width: Pixels, size: f32, weight: FontWeight, w: &Window) -> SharedString {
    if width >= px((value.len() + 1) as f32 * size) {
        return value.to_owned().into();
    }
    let style = w.text_style();
    let shape = |text: SharedString| {
        let mut run = style.to_run(text.len());
        run.font = gpui::font("Microsoft YaHei UI");
        run.font.weight = weight;
        w.text_system().shape_line(text, px(size), &[run], None)
    };
    let line = shape(value.to_owned().into());
    if line.width <= width {
        return line.text;
    }
    let (stem, suffix) = split_suffix(value);
    // On a narrow tab, four trailing CJK graphemes plus the extension
    // may already occupy the entire label. Give priority to the extension,
    // with at least one leading glyph where there is room.
    let mut keep = stem.len();
    let mut tail = shape(format!("…{suffix}").into());
    if !suffix.is_empty() && tail.width > width {
        tail = shape("…".into());
    } else {
        for count in [4, 2, 1] {
            if let Some((at, _)) = stem.grapheme_indices(true).rev().nth(count - 1)
                && at > 0
            {
                let candidate = shape(format!("…{}{}", &stem[at..], suffix).into());
                if candidate.width + px(size + 1.) <= width {
                    keep = at;
                    tail = candidate;
                    break;
                }
            }
        }
    }
    let limit = line
        .index_for_x((width - tail.width - px(1.)).max(px(0.)))
        .unwrap_or(0);
    format!("{}{}", cut(&stem[..keep], limit), tail.text).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_keep_a_short_extension_including_non_ascii_text() {
        assert_eq!(cut("a👩‍💻b", 6), "a");
        assert_eq!(cut("a👩‍💻b", 12), "a👩‍💻");
        assert_eq!(split_suffix("資料/測試.文本"), ("資料/測試", ".文本"));
        assert_eq!(split_suffix("emoji-👩‍💻.tar.gz"), ("emoji-👩‍💻.tar", ".gz"));
        for name in [
            "目录.v1/file",
            ".config",
            "目录/.config",
            "name.",
            "file.1234567890123",
        ] {
            assert_eq!(split_suffix(name), (name, ""));
        }
    }
}
