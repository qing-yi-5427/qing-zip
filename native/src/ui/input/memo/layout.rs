//! Byte ranges for soft wraps and real line separators. The buffer itself
//! always retains the original line endings, including a final empty row.
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn lines(text: &str, mut wrap: impl FnMut(&str, &mut Vec<usize>)) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut candidates = Vec::new();
    let mut paragraph = |start: usize, end: usize| {
        let line = &text[start..end];
        let mut from = 0;
        if !line.is_empty() {
            candidates.clear();
            wrap(line, &mut candidates);
            if !candidates.is_empty() {
                // A glyph boundary can be inside a grapheme (modifiers, ZWJ,
                // combining marks). Move it forward to the next full cluster.
                let mut clusters = line.grapheme_indices(true).map(|(i, _)| i).peekable();
                for &index in &candidates {
                    while clusters.peek().is_some_and(|&i| i < index) {
                        clusters.next();
                    }
                    if let Some(&to) = clusters.peek()
                        && to > from
                    {
                        rows.push(start + from..start + to);
                        from = to;
                    }
                }
            }
        }
        rows.push(start + from..end);
    };
    let mut start = 0;
    for (at, separator) in text.match_indices(['\r', '\n', '\u{85}', '\u{2028}', '\u{2029}']) {
        if at < start {
            continue;
        }
        paragraph(start, at);
        start = at + separator.len();
        if separator == "\r" && text.as_bytes().get(start) == Some(&b'\n') {
            start += 1;
        }
    }
    paragraph(start, text.len());
    rows
}

pub(super) fn row_at(rows: &[Range<usize>], byte: usize, trailing: bool) -> usize {
    let line = rows
        .partition_point(|row| row.start <= byte)
        .saturating_sub(1);
    if trailing && line > 0 && rows[line - 1].end == byte {
        line - 1
    } else {
        line
    }
}

pub(in crate::ui::input) fn accepted(text: &str, retained: usize) -> Result<&str, &'static str> {
    if text.contains('\0') {
        return Err("内容含有空字符，未更改");
    }
    // Encoded size is checked by the ZIP writer using the chosen codepage.
    // A legacy character can take more bytes in the UTF-8 editing buffer.
    if retained.saturating_add(text.len()) > 262_144 {
        return Err("输入过长，内容未更改");
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_endings_keep_their_exact_byte_ranges() {
        let s = "a\r\n中\r\n\nx\rz\u{2028}e\u{85}\u{2029}";
        let rows = lines(s, |_, _| {});
        let parts: Vec<_> = rows.iter().map(|r| &s[r.clone()]).collect();
        assert_eq!(parts, ["a", "中", "", "x", "z", "e", "", ""]);
        assert_eq!(row_at(&rows, 1, false), 0);
        assert_eq!(row_at(&rows, 2, false), 0);
        assert_eq!(row_at(&rows, 3, true), 1);
        assert_eq!(row_at(&rows, s.len(), false), rows.len() - 1);
        let empty = lines("", |_, _| unreachable!());
        assert_eq!(empty.len(), 1);
        assert_eq!(empty[0], 0..0);
    }

    #[test]
    fn wrapping_has_two_caret_positions_but_no_embedded_break() {
        let s = "拼e\u{301}👩‍💻完成";
        let rows = lines(s, |_, stops| stops.extend([1, 3, 4, 6, 7, 8, 100]));
        let parts: Vec<_> = rows.iter().map(|r| &s[r.clone()]).collect();
        assert_eq!(parts, ["拼", "e\u{301}", "👩‍💻", "完成"]);
        assert_eq!(parts.concat(), s);
        assert_eq!(row_at(&rows, 6, true), 1);
        assert_eq!(row_at(&rows, 6, false), 2);
    }

    #[test]
    fn paste_preserves_linebreaks_and_literal_escapes() {
        let s = "代码\\n不是换行\r\n\r\n末尾\\\n";
        assert_eq!(accepted(s, 0), Ok(s));
        assert!(accepted("\r\n", 262_143).is_err());
        assert!(accepted("前\0后", 0).is_err());
        assert_eq!(accepted(&"中".repeat(65_535), 0).unwrap().len(), 196_605);
    }
}
