//! Selection uses UTF-8 byte offsets internally and UTF-16 offsets at the IME
//! boundary. Never slice inside a surrogate pair or a grapheme on key presses.
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn from_utf16(s: &str, units: usize) -> usize {
    let mut used = 0;
    for (index, c) in s.char_indices() {
        used += c.len_utf16();
        if used > units {
            return index;
        }
    }
    s.len()
}
fn utf16_range(s: &str, r: Range<usize>) -> Range<usize> {
    from_utf16(s, r.start)..from_utf16(s, r.end.max(r.start))
}

#[derive(Clone, Default)]
pub(super) struct Buffer {
    pub text: String,
    pub anchor: usize,
    pub head: usize,
    pub mark: Option<Range<usize>>,
}
impl Buffer {
    pub fn set(&mut self, text: String) {
        self.head = text.len();
        self.anchor = self.head;
        self.mark = None;
        self.text = text;
    }
    pub fn needs_sync(&self, text: &str) -> bool {
        self.mark.is_none() && self.text != text
    }
    pub fn range(&self) -> Range<usize> {
        self.head.min(self.anchor)..self.head.max(self.anchor)
    }
    pub fn utf16(&self, i: usize) -> usize {
        self.text[..i].encode_utf16().count()
    }
    pub fn units(&self, r: Range<usize>) -> Range<usize> {
        self.utf16(r.start)..self.utf16(r.end)
    }
    pub fn native(&self, r: Range<usize>) -> Range<usize> {
        utf16_range(&self.text, r)
    }
    pub fn move_to(&mut self, i: usize, extend: bool) {
        self.head = i.min(self.text.len());
        if !extend {
            self.anchor = self.head;
        }
    }
    pub fn adjacent(&self, forward: bool, word: bool) -> usize {
        if forward {
            let s = &self.text[self.head..];
            let n = if word {
                s.split_word_bound_indices().nth(1).map(|(i, _)| i)
            } else {
                s.grapheme_indices(true).nth(1).map(|(i, _)| i)
            };
            self.head + n.unwrap_or(s.len())
        } else {
            let s = &self.text[..self.head];
            if word {
                s.split_word_bound_indices()
                    .next_back()
                    .map_or(0, |(i, _)| i)
            } else {
                s.grapheme_indices(true).next_back().map_or(0, |(i, _)| i)
            }
        }
    }
    pub fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        mark: bool,
        sub: Option<Range<usize>>,
    ) {
        let r = range
            .map(|r| self.native(r))
            .or_else(|| self.mark.clone())
            .unwrap_or_else(|| self.range());
        let start = r.start;
        let end = start + text.len();
        self.text.replace_range(r, text);
        self.mark = (mark && !text.is_empty()).then_some(start..end);
        if let Some(sub) = sub {
            let r = utf16_range(text, sub);
            self.anchor = start + r.start;
            self.head = start + r.end;
        } else {
            self.head = end;
            self.anchor = end;
        }
    }
    pub fn displayed(&self, i: usize, secret: bool) -> usize {
        if secret {
            self.text[..i].chars().count() * '•'.len_utf8()
        } else {
            i
        }
    }
    pub fn underlying(&self, i: usize, secret: bool) -> usize {
        if secret {
            self.text
                .char_indices()
                .nth(i / '•'.len_utf8())
                .map_or(self.text.len(), |(n, _)| n)
        } else {
            self.text.floor_char_boundary(i.min(self.text.len()))
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf16_selection_inside_composition_is_relative_to_inserted_text() {
        let mut b = Buffer::default();
        b.set("前😀.zip".into());
        b.replace(Some(1..3), "拼音", true, Some(1..2));
        assert_eq!(b.text, "前拼音.zip");
        assert_eq!(&b.text[b.range()], "音");
        b.replace(None, "拼", false, None);
        assert_eq!(b.text, "前拼.zip");
        assert_eq!(b.units(b.range()), 2..2);
        assert!(b.mark.is_none());
    }
    #[test]
    fn late_result_preserves_the_next_conversion_and_its_selection() {
        for (commit, expected) in [("照片", "A/📁照片"), ("", "A/📁")] {
            let mut b = Buffer::default();
            b.set("A/📁".into());
            b.replace(None, "zhao", true, Some(1..4));
            assert!(!b.needs_sync("A/📁"));
            assert!(!b.needs_sync(""));
            assert_eq!(&b.text[b.range()], "hao");
            b.replace(None, "zhaopian", true, Some(8..8));
            assert!(!b.needs_sync("A/📁"));
            b.replace(None, commit, false, None);
            assert_eq!(b.text, expected);
            assert_eq!(
                b.units(b.range()),
                expected.encode_utf16().count()..expected.encode_utf16().count()
            );
            assert!(!b.needs_sync(expected));
            assert!(b.needs_sync(""));
        }
    }

    #[test]
    fn masks_and_graphemes_follow_underlying_byte_boundaries() {
        let mut b = Buffer::default();
        b.set("密🙂e\u{301}".into());
        for (i, _) in b.text.char_indices() {
            assert_eq!(b.underlying(b.displayed(i, true), true), i);
        }
        assert_eq!(b.adjacent(false, false), "密🙂".len());
        assert_eq!(b.native(2..3), "密".len().."密🙂".len());
    }
}
