use std::sync::Arc;

/// Focus moves independently of selection, in both details and icon views.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Move {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

impl Move {
    /// Resolve movement within a non-empty list or grid, clamping to the last item.
    pub fn target(
        self,
        cursor: usize,
        count: usize,
        columns: usize,
        page_rows: usize,
    ) -> usize {
        let last = count.saturating_sub(1);
        let columns = columns.max(1);
        let page = columns.saturating_mul(page_rows.max(1));
        match self {
            Self::Up => cursor.saturating_sub(columns),
            Self::Down => cursor.saturating_add(columns),
            Self::Left => cursor.saturating_sub(1),
            Self::Right => cursor.saturating_add(1),
            Self::PageUp => cursor.saturating_sub(page),
            Self::PageDown => cursor.saturating_add(page),
            Self::Home => 0,
            Self::End => last,
        }
        .min(last)
    }
}

/// Bitmap keyed by the currently displayed order. Hidden rows cannot be left
/// selected. Select-all on 100,000 entries uses 12.5 KB, with no path copies.
#[derive(Clone, Default)]
pub(crate) struct Selection {
    words: Arc<Vec<u64>>,
    count: usize,
    pub(crate) anchor: Option<usize>,
    pub(crate) cursor: Option<usize>,
}

impl Selection {
    pub(crate) fn len(&self) -> usize {
        self.count
    }

    pub(crate) fn contains(&self, pos: usize) -> bool {
        self.words
            .get(pos / 64)
            .is_some_and(|word| word & (1 << (pos % 64)) != 0)
    }

    pub(crate) fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.words
            .iter()
            .copied()
            .enumerate()
            .flat_map(|(block, mut word)| {
                std::iter::from_fn(move || {
                    if word == 0 {
                        return None;
                    }
                    let index = word.trailing_zeros() as usize;
                    word &= word - 1;
                    Some(block * 64 + index)
                })
            })
    }

    pub(crate) fn clear(&mut self) {
        self.words = Arc::default();
        self.count = 0;
    }

    pub(crate) fn set(&mut self, pos: usize, on: bool) {
        if self.contains(pos) == on {
            return;
        }
        let words = Arc::make_mut(&mut self.words);
        let block = pos / 64;
        let bit = 1 << (pos % 64);
        if on {
            if block >= words.len() {
                words.resize(block + 1, 0);
            }
            words[block] |= bit;
            self.count += 1;
        } else {
            words[block] &= !bit;
            self.count -= 1;
        }
    }

    pub(crate) fn all(&mut self, count: usize, invert: bool) {
        let words = Arc::make_mut(&mut self.words);
        words.resize(count.div_ceil(64), 0);
        if invert {
            words.iter_mut().for_each(|w| *w = !*w);
            self.count = count - self.count;
        } else {
            words.fill(u64::MAX);
            self.count = count;
        }
        let remainder = count % 64;
        if remainder > 0 {
            *words.last_mut().unwrap() &= (1 << remainder) - 1;
        }
    }

    /// Only selectable positions ever become anchors or cursors.
    pub(crate) fn select(
        &mut self,
        pos: usize,
        ctrl: bool,
        shift: bool,
        allowed: impl Fn(usize) -> bool,
    ) {
        if !allowed(pos) {
            return;
        }
        if let Some(anchor) = self.anchor.filter(|_| shift) {
            if !ctrl {
                self.clear();
            }
            for i in anchor.min(pos)..=anchor.max(pos) {
                if allowed(i) {
                    self.set(i, true);
                }
            }
        } else {
            let on = !ctrl || !self.contains(pos);
            if !ctrl {
                self.clear();
            }
            self.set(pos, on);
            self.anchor = Some(pos);
        }
        self.cursor = Some(pos);
    }

    /// Translate positions by stable row identity. Used after search, sort,
    /// pagination and refresh, never while painting or moving the pointer.
    pub(crate) fn remap(&self, old: &[usize], new: &[usize]) -> Self {
        if self.count == 0 && self.anchor.is_none() && self.cursor.is_none() {
            return Self::default();
        }
        let mut mask = Selection::default();
        for index in self.indices() {
            mask.set(old[index], true);
        }
        let anchor = self.anchor.map(|index| old[index]);
        let cursor = self.cursor.map(|index| old[index]);
        let mut result = Self::default();
        for (i, &id) in new.iter().enumerate() {
            if mask.contains(id) {
                result.set(i, true);
            }
            if Some(id) == anchor {
                result.anchor = Some(i);
            }
            if Some(id) == cursor {
                result.cursor = Some(i);
            }
        }
        result
    }
}

/// Only * and ? are special. Resume at the last star instead of recursing.
pub(crate) fn matches_mask(mask: &[char], name: &str) -> bool {
    let mut part = 0;
    let mut rest = name;
    let mut retry = None;
    while let Some(next) = rest.chars().next() {
        match mask.get(part) {
            Some('*') => {
                part += 1;
                if part == mask.len() {
                    return true;
                }
                retry = Some((part, rest));
            }
            Some(c) if *c == '?' || *c == next || c.to_uppercase().eq(next.to_uppercase()) => {
                rest = &rest[next.len_utf8()..];
                part += 1;
            }
            _ => {
                let Some((star, tail)) = retry else {
                    return false;
                };
                let Some(skip) = tail.chars().next() else {
                    return false;
                };
                rest = &tail[skip.len_utf8()..];
                part = star;
                retry = Some((part, rest));
            }
        }
    }
    mask[part..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_leaf_mask_matches_scalars_and_literal_punctuation() {
        for (mask, name, expected) in [
            ("*", "", true),
            ("?", "", false),
            ("", "a", false),
            ("*.TXT", "archive.txt", true),
            ("*.txt", "file.txt.bak", false),
            ("*.*", "README", false),
            ("a?c", "abc", true),
            ("*ab?c*xy", "00ab00ab1c2xy", true),
            ("**a**?", "a", false),
            ("a[1].*", "a[1].md", true),
            ("a[1].*", "a1.md", false),
            ("*.zip", "archive.ZIP", true),
            ("*ss", "xß", false),
            ("图片?.webp", "图片🪶.webp", true),
        ] {
            assert_eq!(
                matches_mask(&mask.chars().collect::<Vec<_>>(), name),
                expected,
                "{mask} {name}"
            );
        }
    }

    #[test]
    fn bitmaps_remain_bounded_at_word_edges_and_clones_are_isolated() {
        for count in [0, 1, 63, 64, 65, 128, 130, 100_001] {
            let mut selection = Selection::default();
            selection.all(count, false);
            let before = selection.clone();
            selection.all(count, true);
            assert_eq!(selection.len(), 0);
            assert_eq!(selection.indices().next(), None);
            assert_eq!(before.len(), count);
            assert!(before.indices().eq(0..count));
        }
    }
}
