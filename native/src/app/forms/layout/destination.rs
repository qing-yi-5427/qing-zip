//! Visual wrapping only. The UIA label and the copy action use the unsplit estimate.
use gpui::{Pixels, SharedString, Window, font, px};

// Choose separators using the already-shaped line. For a segment wider
// than the control, GPUI still handles the glyph/cluster boundaries.
fn wrap(text: &str, width: Pixels, mut at: impl FnMut(usize) -> Pixels) -> Option<String> {
    if width <= px(0.) {
        return None;
    }
    let (mut start, mut origin) = (0, px(0.));
    let mut candidate = (start, origin);
    let mut result = String::new();
    let mut pos = 0;
    for segment in text.split_inclusive(['\\', '/']) {
        pos += segment.len();
        let x = at(pos);
        if candidate.0 > start && x - origin > width {
            result.push_str(&text[start..candidate.0]);
            result.push('\n');
            (start, origin) = candidate;
        }
        // Keep a Windows UNC prefix or an extended path prefix attached to
        // the server or drive rather than printing separators on their own.
        if segment.len() > 1 && !(start == 0 && matches!(&text[..pos], "\\\\?\\" | "\\\\.\\")) {
            candidate = (pos, x);
        }
    }
    if result.is_empty() {
        return None;
    }
    result.push_str(&text[start..]);
    Some(result)
}

pub(super) fn label(value: &str, width: Pixels, w: &Window) -> SharedString {
    let text: SharedString = value.to_owned().into();
    let size = px(13.);
    // Short estimates already fit. Do not shape an unbounded single line
    // while handling a pasted or generated long path.
    if text.len() > 4096 || width >= size * (text.len() + 1) as f32 {
        return text;
    }
    let mut run = w.text_style().to_run(text.len());
    run.font = font("Microsoft YaHei UI");
    let line = w.text_system().shape_line(text, size, &[run], None);
    if line.width <= width {
        return line.text;
    }
    // Visit glyphs once even for deeply nested paths. Use the same byte
    // boundaries and fallback width as LineLayout::x_for_index.
    let wrapped = {
        let mut glyphs = line.runs.iter().flat_map(|r| &r.glyphs).peekable();
        wrap(value, width, |i| {
            while glyphs.peek().is_some_and(|g| g.index < i) {
                glyphs.next();
            }
            glyphs.peek().map_or(line.width, |g| g.position.x)
        })
    };
    wrapped.map(SharedString::from).unwrap_or(line.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(s: &str, width: f32) -> String {
        wrap(s, px(width), |i| px(s[..i].chars().count() as f32)).unwrap_or_else(|| s.to_owned())
    }

    #[test]
    fn wrap_before_the_final_component_instead_of_just_before_its_last_letter() {
        assert_eq!(rows("G:\\素材\\年度档案", 9.), "G:\\素材\\\n年度档案");
        assert_eq!(rows("G:\\素材\\年度档案", 10.), "G:\\素材\\年度档案");
        assert_eq!(rows("C:\\a\\b\\c\\d", 5.), "C:\\a\\\nb\\c\\d");
    }

    #[test]
    fn layout_preserves_unc_separators_and_unicode() {
        for path in [
            r"\\server\共享\资料",
            r"\\?\D:\资料\归档",
            "C:\\很长的资料文件名\\👩‍💻\\e\u{301}a",
            "L:/my files/example.csv（遇重名编号）",
        ] {
            let rendered = rows(path, 5.);
            assert_eq!(rendered.replace('\n', ""), path);
            assert!(!rendered.starts_with("\\\\\n"));
            assert!(!rendered.starts_with("\\\\?\\\n"));
            assert!(
                rendered
                    .split_inclusive('\n')
                    .all(|part| !part.ends_with('\n')
                        || part.ends_with("\\\n")
                        || part.ends_with("/\n"))
            );
        }
    }
}
