//! Keep the exact decoded text and one byte offset per virtual row. A 2 MiB
//! file containing only line breaks must not allocate millions of Strings.
use unicode_segmentation::UnicodeSegmentation;
mod pane;
mod selection;
pub(in crate::app::forms) use pane::TextPane;

const MAX_ROW_BYTES: usize = 2048;

fn width(cluster: &str, column: usize) -> usize {
    if cluster == "\t" {
        4 - column % 4
    } else if cluster.is_ascii() {
        1
    } else {
        2
    }
}

pub(in crate::app::forms) struct TextView {
    text: String,
    starts: Vec<u32>,
}

impl TextView {
    pub(super) fn new(text: String, columns: usize) -> Self {
        // The decoder reads up to 2 MiB before converting to UTF-8.
        debug_assert!(u32::try_from(text.len()).is_ok());
        let mut starts = vec![0];
        let mut column = 0usize;
        for (i, cluster) in text.grapheme_indices(true) {
            if matches!(cluster, "\n" | "\r" | "\r\n" | "\x0c") {
                starts.push((i + cluster.len()) as u32);
                column = 0;
                continue;
            }
            let end = i + cluster.len();
            if column != 0
                && (column + width(cluster, column) > columns
                    || end - *starts.last().unwrap() as usize > MAX_ROW_BYTES)
            {
                starts.push(i as u32);
                column = 0;
            }
            // Do not hand the UI a multi-megabyte glyph run consisting
            // of one base character and repeated combining marks.
            if cluster.len() > MAX_ROW_BYTES {
                let mut offset = i;
                while end - offset > MAX_ROW_BYTES {
                    offset += MAX_ROW_BYTES;
                    while !text.is_char_boundary(offset) {
                        offset -= 1;
                    }
                    starts.push(offset as u32);
                }
            }
            column += width(cluster, column);
        }
        starts.shrink_to_fit();
        Self { text, starts }
    }

    pub(in crate::app::forms) fn len(&self) -> usize {
        self.starts.len()
    }

    pub(in crate::app::forms) fn viewport_height(
        &self,
        window_height: f32,
        password: bool,
        alert: bool,
    ) -> f32 {
        // Reserve the sheet margins, header, metadata, encoding and footer
        // before taking a whole number of rows. The text list owns End, so
        // its last row must not require a second scroll of the outer sheet.
        let fixed = 42. + 244. + if password { 122. } else { 0. } + if alert { 88. } else { 0. };
        let available = (window_height - fixed).min(window_height * 0.54);
        let rows = ((available / 22.).floor() as usize).clamp(2, self.len().max(2));
        (rows * 22) as f32
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(in crate::app::forms) fn line(&self, index: usize) -> String {
        let line = &self.text[self.bytes_in(index)];
        if !line.contains('\t') {
            return line.to_owned();
        }
        let mut out = String::new();
        let mut column = 0;
        for cluster in line.graphemes(true) {
            let step = width(cluster, column);
            if cluster == "\t" {
                out.push_str(&"    "[..step]);
            } else {
                out.push_str(cluster);
            }
            column += step;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_raw_unicode_tabs_and_all_newline_forms() {
        let original = "甲\tx\r\n乙\r😀e\n\nabc\x0c";
        let view = TextView::new(original.to_owned(), 8);
        assert_eq!(view.text(), original);
        let lines: Vec<_> = (0..view.len()).map(|i| view.line(i)).collect();
        assert_eq!(lines, ["甲  x", "乙", "😀e", "", "abc", ""]);
    }

    #[test]
    fn wraps_long_lines_without_losing_codepoints_or_adding_empty_lines() {
        let view = TextView::new("abcd中e☀f\n".to_owned(), 4);
        let lines: Vec<_> = (0..view.len()).map(|i| view.line(i)).collect();
        assert_eq!(lines, ["abcd", "中e", "☀f", ""]);
        assert_eq!(TextView::new(String::new(), 4).line(0), "");
    }

    #[test]
    fn keeps_accents_and_emoji_together_while_bounding_individual_rows() {
        let view = TextView::new("abc👩‍💻e\u{301}\tX".into(), 4);
        assert_eq!(view.line(0), "abc");
        assert_eq!(view.line(1), "👩‍💻e\u{301}");
        assert_eq!(view.line(2), "    ");
        assert_eq!(view.line(3), "X");
        let source = format!("a{}", "\u{301}".repeat(MAX_ROW_BYTES * 3));
        let view = TextView::new(source.clone(), 60);
        assert!((0..view.len()).all(|i| view.line(i).len() <= MAX_ROW_BYTES));
        assert_eq!(
            (0..view.len()).map(|i| view.line(i)).collect::<String>(),
            source
        );
    }

    #[test]
    fn final_row_remains_above_action_buttons_on_short_and_protected_sheets() {
        let view = TextView::new("text\n".repeat(50), 80);
        for height in [490., 512., 524., 640., 780., 940.] {
            for protected in [false, true] {
                let viewport = view.viewport_height(height, protected, false);
                let controls = 282. + if protected { 120. } else { 0. };
                assert!(viewport >= 44. && viewport + controls <= height);
                assert_eq!(viewport % 22., 0.);
            }
        }
        assert_eq!(view.viewport_height(780., false, false), 418.);
        assert_eq!(view.viewport_height(524., false, false), 220.);
        assert_eq!(
            TextView::new("x".into(), 80).viewport_height(780., false, false),
            44.
        );
        assert_eq!(view.viewport_height(490., true, true), 44.);
    }

    #[test]
    fn dense_newline_index_retains_only_four_bytes_per_row() {
        let n = 2 * 1024 * 1024;
        let view = TextView::new("\n".repeat(n), 80);
        assert_eq!(view.len(), n + 1);
        assert_eq!(std::mem::size_of_val(view.starts.as_slice()), (n + 1) * 4);
        assert_eq!(view.line(n), "");
    }
}
