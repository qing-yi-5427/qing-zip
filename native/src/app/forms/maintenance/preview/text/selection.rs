//! Caret and selection endpoints are offsets in the original UTF-8 buffer.
//! Visual rows add soft wraps and expand tabs. Neither changes copied bytes.
use super::{TextView, width};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Selection {
    anchor: usize,
    head: usize,
    drag: Option<Range<usize>>,
    pub preferred_x: Option<f32>,
}

impl Selection {
    pub fn span(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn copy_range(&self, view: &TextView) -> Range<usize> {
        let span = self.span();
        if span.is_empty() {
            0..view.text().len()
        } else {
            span
        }
    }

    pub fn head(&self) -> usize {
        self.head
    }

    pub fn place(&mut self, at: usize, extend: bool) {
        if !extend {
            self.anchor = at;
        }
        self.head = at;
        self.preferred_x = None;
        self.drag = None;
    }

    pub fn select_all(&mut self, len: usize) {
        self.place(0, false);
        self.place(len, true);
    }

    pub fn press(&mut self, hit: Range<usize>, extend: bool) {
        self.place(hit.start, extend);
        self.head = hit.end;
        self.drag = Some(if extend {
            self.anchor..self.anchor
        } else {
            hit
        });
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn drag_to(&mut self, at: usize) {
        let Some(start) = &self.drag else { return };
        if at < start.start {
            self.anchor = start.end;
            self.head = at;
        } else {
            self.anchor = start.start;
            self.head = at.max(start.end);
        }
    }

    pub fn release(&mut self) {
        self.drag = None;
    }
}

impl TextView {
    pub(super) fn copy_text(&self, range: Range<usize>) -> Result<String, String> {
        self.text
            .get(range)
            .map(str::to_owned)
            .ok_or_else(|| "文本范围已失效。".to_owned())
    }

    pub(super) fn bytes_in(&self, row: usize) -> Range<usize> {
        let start = self.starts[row] as usize;
        let end = self
            .starts
            .get(row + 1)
            .map_or(self.text.len(), |x| *x as usize);
        let line = self.text[start..end].trim_end_matches(['\r', '\n', '\x0c']);
        start..start + line.len()
    }

    pub(super) fn row_for(&self, byte: usize) -> usize {
        self.starts
            .partition_point(|&i| (i as usize) <= byte)
            .saturating_sub(1)
    }

    /// Highlight only the visible part. A selected newline gets a small
    /// cell at the end of the row, but a soft wrap has no extra byte.
    pub(super) fn highlight(
        &self,
        row: usize,
        selected: &Range<usize>,
        display: &mut String,
    ) -> Option<Range<usize>> {
        if selected.is_empty() {
            return None;
        }
        let bytes = self.bytes_in(row);
        if selected.end <= bytes.start || selected.start > bytes.end {
            return None;
        }
        let start = self.display_offset(row, selected.start);
        let end = if selected.end > bytes.end {
            if self
                .starts
                .get(row + 1)
                .is_some_and(|&next| (next as usize) > bytes.end)
            {
                display.push(' ');
            }
            display.len()
        } else {
            self.display_offset(row, selected.end)
        };
        (start < end).then_some(start..end)
    }

    // A visual hit may land inside an expanded tab or a multi-code-point
    // glyph. Snap to one edge of the cluster, never to an interior byte.
    fn map_offset(&self, row: usize, offset: usize, from_screen: bool) -> usize {
        let span = self.bytes_in(row);
        let text = &self.text[span.clone()];
        let (input, base) = if from_screen {
            (offset, span.start)
        } else {
            (offset.saturating_sub(span.start), 0)
        };
        if input == 0 {
            return base;
        }
        if text.is_ascii() && !text.contains('\t') {
            return base + input.min(text.len());
        }
        let (mut at, mut target, mut column) = (0, base, 0);
        for grapheme in text.graphemes(true) {
            let cells = width(grapheme, column);
            let raw = grapheme.len();
            let visible = if grapheme == "\t" { cells } else { raw };
            let (before, after) = if from_screen {
                (visible, raw)
            } else {
                (raw, visible)
            };
            if input < at + before {
                return target + if (input - at) * 2 >= before { after } else { 0 };
            }
            at += before;
            target += after;
            column += cells;
        }
        target
    }

    pub(super) fn source_offset(&self, row: usize, display: usize) -> usize {
        self.map_offset(row, display, true)
    }

    pub(super) fn display_offset(&self, row: usize, source: usize) -> usize {
        self.map_offset(row, source, false)
    }

    pub(super) fn word_at(&self, row: usize, byte: usize) -> Range<usize> {
        let span = self.bytes_in(row);
        let at = byte.clamp(span.start, span.end.saturating_sub(1).max(span.start));
        self.text[span.clone()]
            .split_word_bound_indices()
            .map(|(i, word)| span.start + i..span.start + i + word.len())
            .find(|range| range.contains(&at))
            .unwrap_or(span.start..span.start)
    }

    pub(super) fn previous_word(&self, head: usize) -> usize {
        let mut row = self.row_for(head);
        let mut span = self.bytes_in(row);
        if span.start == head && row > 0 {
            row -= 1;
            span = self.bytes_in(row);
            if span.end < head {
                return span.end;
            }
        }
        self.text[span.start..head]
            .split_word_bound_indices()
            .rfind(|(_, part)| !part.trim().is_empty())
            .map_or(span.start, |(at, _)| span.start + at)
    }

    pub(super) fn next_word(&self, head: usize) -> usize {
        let span = self.bytes_in(self.row_for(head));
        if span.end == head {
            return self.step(head, false);
        }
        self.text[head..span.end]
            .split_word_bound_indices()
            .skip(1)
            .find(|(_, part)| !part.trim().is_empty())
            .map_or(span.end, |(at, _)| head + at)
    }

    pub(super) fn step(&self, head: usize, backward: bool) -> usize {
        let row = self.row_for(head);
        let mut span = self.bytes_in(row);
        if backward {
            if head == span.start && row > 0 {
                span = self.bytes_in(row - 1);
                if span.end < head {
                    return span.end;
                }
            }
            self.text[span.start..head]
                .grapheme_indices(true)
                .next_back()
                .map_or(span.start, |(i, _)| span.start + i)
        } else {
            if head >= span.end && row + 1 < self.len() {
                span = self.bytes_in(row + 1);
                if span.start > head {
                    return span.start;
                }
            }
            self.text[head..span.end]
                .graphemes(true)
                .next()
                .map_or(head, |g| head + g.len())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Selection, TextView};

    #[test]
    fn display_tabs_and_combining_marks_never_change_source_bytes() {
        let text = "A\t中e\u{301}\r\n🙂\tZ".to_string();
        let view = TextView::new(text, 80);
        assert_eq!(view.line(0), "A   中e\u{301}");
        assert_eq!(view.source_offset(0, 2), 1);
        assert_eq!(view.source_offset(0, 3), 2);
        assert_eq!(view.display_offset(0, 2), 4);
        assert_eq!(view.source_offset(0, 5), 2);
        let selection = view.source_offset(0, 1)..view.source_offset(1, 4);
        assert_eq!(&view.text()[selection], "\t中e\u{301}\r\n🙂");
        for row in 0..view.len() {
            for i in 0..=view.line(row).len() {
                assert!(view.text().is_char_boundary(view.source_offset(row, i)));
            }
        }
    }

    #[test]
    fn character_steps_cross_soft_wraps_and_keep_newlines_whole() {
        let view = TextView::new("abcde\u{301}\r\n\n中😀".into(), 4);
        assert_eq!(view.line(0), "abcd");
        let mut head = 0;
        for cluster in ["a", "b", "c", "d", "e\u{301}", "\r\n", "\n", "中", "😀"] {
            let next = view.step(head, false);
            assert_eq!(&view.text()[head..next], cluster);
            assert_eq!(view.step(next, true), head);
            head = next;
        }
        assert_eq!(view.step(head, false), head);
        assert_eq!(view.step(0, true), 0);
    }

    #[test]
    fn selected_word_survives_drag_reversal_and_release() {
        let view = TextView::new("one two three".into(), 80);
        let mut s = Selection::default();
        s.press(view.word_at(0, 5), false);
        assert_eq!(&view.text()[s.span()], "two");
        s.drag_to(0);
        assert_eq!(&view.text()[s.span()], "one two");
        s.drag_to(13);
        assert_eq!(&view.text()[s.span()], "two three");
        s.release();
        s.drag_to(2);
        assert_eq!(&view.text()[s.span()], "two three");
        s.place(5, false);
        s.place(2, true);
        assert_eq!(s.span(), 2..5);
        s.select_all(view.text().len());
        assert_eq!(s.span(), 0..view.text().len());
    }

    #[test]
    fn empty_lines_and_final_delimiters_are_safe_caret_targets() {
        for source in ["", "\n", "\r\n", "\n\n", "a\r\nb\n", "a\tb\r\n", "👩‍💻\n"] {
            let view = TextView::new(source.into(), 80);
            let mut head = 0;
            for _ in 0..=source.len() {
                let next = view.step(head, false);
                assert!(source.is_char_boundary(next));
                if head == next {
                    break;
                }
                assert_eq!(view.step(next, true), head);
                head = next;
            }
            assert_eq!(head, source.len(), "unreachable end in {source:?}");
            for row in 0..view.len() {
                let span = view.bytes_in(row);
                assert_eq!(view.display_offset(row, span.start), 0);
                assert_eq!(view.source_offset(row, view.line(row).len()), span.end);
            }
        }
    }

    #[test]
    fn only_selected_hard_breaks_receive_a_visual_cell() {
        let view = TextView::new("abcde\r\n\nZ".into(), 4);
        for (row, expected) in ["abcd", "e ", " ", "Z"].iter().enumerate() {
            let mut line = view.line(row);
            let marked = view.highlight(row, &(0..view.text().len()), &mut line);
            assert_eq!(&line, expected);
            assert_eq!(marked, Some(0..line.len()));
        }
        let mut line = view.line(1);
        assert_eq!(view.highlight(1, &(5..7), &mut line), Some(1..2));
        assert_eq!(line, "e ");
        assert_eq!(view.text(), "abcde\r\n\nZ");
    }

    #[test]
    fn word_navigation_respects_blank_lines_and_unicode_boundaries() {
        let view = TextView::new("abc def\r\n\n中文".into(), 80);
        assert_eq!(view.next_word(0), 4);
        assert_eq!(view.previous_word(4), 0);
        assert_eq!(view.previous_word(7), 4);
        assert_eq!(view.next_word(7), 9);
        assert_eq!(view.previous_word(9), 7);
        assert_eq!(view.next_word(9), 10);
        assert_eq!(view.previous_word(10), 9);
        let next = view.next_word(10);
        assert!(view.text().is_char_boundary(next) && next > 10);
        assert_eq!(view.previous_word(next), 10);
    }

    #[test]
    fn copy_uses_exact_original_bytes_for_reversed_and_unselected_ranges() {
        let raw = "头A\t中文e\u{301}\r\n👩‍💻\n尾";
        let view = TextView::new(raw.into(), 4);
        let mut s = Selection::default();
        assert_eq!(view.copy_text(s.copy_range(&view)).unwrap(), raw);
        s.place(raw.find("\n尾").unwrap(), false);
        s.place("头".len(), true);
        assert_eq!(
            view.copy_text(s.copy_range(&view)).unwrap(),
            "A\t中文e\u{301}\r\n👩‍💻"
        );
        s.place(0, false);
        s.select_all(raw.len());
        assert_eq!(view.copy_text(s.copy_range(&view)).unwrap(), raw);
        assert!(view.copy_text(1..3).is_err());
        assert!(view.copy_text(0..raw.len() + 1).is_err());
    }
}
