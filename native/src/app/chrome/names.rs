//! Preserve the archive extension and expose the full name on hover.
//! The DirectWrite glyph advances can differ from per-character estimates.
use gpui::{Pixels, SharedString, Window, px};
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn shorten(name: &str, archive: bool, width: Pixels, window: &Window) -> Option<String> {
    // Most directory labels don't need measuring at all.
    if px((name.len() + 1) as f32 * 13.) < width {
        return None;
    }
    let style = window.text_style();
    let shape = |value: SharedString| {
        let run = style.to_run(value.len());
        window
            .text_system()
            .shape_line(value, px(12.5), &[run], None)
    };
    let line = shape(name.to_owned().into());
    if line.width <= width {
        return None;
    }
    let suffix = if archive { suffix(name) } else { "" };
    let mut tail = shape(format!("…{suffix}").into());
    if !suffix.is_empty() && tail.width + px(14.) > width {
        tail = shape("…".into());
    }
    let end = line.index_for_x(width - tail.width - px(1.))?;
    Some(format!("{}{}", prefix(name, end), tail.text))
}

// Retain the distinguishing end of a versioned name with the extension.
fn suffix(text: &str) -> &str {
    let Some((stem, extension)) = text.rsplit_once('.') else {
        return "";
    };
    if stem.is_empty() || !(1..=6).contains(&extension.len()) {
        return "";
    }
    let start = stem
        .grapheme_indices(true)
        .rev()
        .take(2)
        .last()
        .map_or(stem.len(), |(i, _)| i);
    &text[start..]
}

fn prefix(text: &str, end: usize) -> &str {
    let stop = text
        .grapheme_indices(true)
        .take_while(|(index, _)| *index <= end)
        .last()
        .map_or(0, |(index, _)| index);
    text[..stop].trim_end_matches([' ', '·', '.', '-', '—', '_'])
}

#[cfg(test)]
mod tests {
    use super::{prefix, suffix};

    #[test]
    fn keeps_file_type_and_version_when_space_allows() {
        assert_eq!(suffix("冬季交付-12.zip"), "12.zip");
        assert_eq!(suffix("北京.7z.002"), "7z.002");
        assert_eq!(suffix("项目归档 · 冬季.zip"), "冬季.zip");
        assert_eq!(suffix("工作目录"), "");
        assert_eq!(suffix(".hidden"), "");
    }
    #[test]
    fn preserves_clusters_and_avoids_gaps_before_ellipsis() {
        assert_eq!(prefix("案卷 2026.zip", 7), "案卷");
        assert_eq!(prefix("A📁包.zip", 3), "A");
        assert_eq!(prefix("a\u{301}b.7z", 1), "");
        assert_eq!(prefix("a\u{301}b.7z", 3), "a\u{301}");
    }
}
