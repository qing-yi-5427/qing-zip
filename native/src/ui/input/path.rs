//! Compact an inactive address for display. Editing, native selection and
//! clipboard operations always use the original UTF-8 buffer.
use super::{Pixels, ShapedLine, SharedString};
use unicode_segmentation::UnicodeSegmentation;

const DOTS: &str = "…";

#[derive(Clone, Copy)]
pub(super) struct Fold {
    root: usize,
    tail: usize,
}

impl Fold {
    pub fn display(self, byte: usize) -> usize {
        if byte < self.tail {
            byte.min(self.root)
        } else {
            self.root + DOTS.len() + (byte - self.tail)
        }
    }

    pub fn source(self, byte: usize) -> usize {
        if byte <= self.root {
            byte
        } else {
            self.tail + byte.saturating_sub(self.root + DOTS.len())
        }
    }
}

fn root_len(text: &str) -> usize {
    match text.as_bytes() {
        [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\' | b'/', ..] => 3,
        [b'\\', b'\\', ..] => 2,
        _ => 0,
    }
}

// Prefer whole components. When the leaf alone is too wide, keep its
// extension and as many whole grapheme clusters as will fit.
fn tail_start(text: &str, minimum: usize) -> Option<usize> {
    let minimum = text.ceil_char_boundary(minimum);
    if let Some((index, _)) = text[minimum..]
        .char_indices()
        .find(|(i, ch)| matches!(ch, '\\' | '/') && minimum + i + 1 < text.len())
    {
        return Some(index + minimum);
    }
    text.grapheme_indices(true)
        .rev()
        .take_while(|(index, _)| *index >= minimum)
        .last()
        .map(|(index, _)| index)
}

pub(super) fn compact(
    line: &mut ShapedLine,
    width: Pixels,
    shape: impl Fn(SharedString) -> ShapedLine,
) -> Option<Fold> {
    let value = line.text.as_ref();
    if line.width <= width || !value.contains(['\\', '/']) {
        return None;
    }
    let root = root_len(value);
    let prefix = format!("{}{DOTS}", &value[..root]);
    let budget = width - shape(prefix.clone().into()).width;
    let required = line.width - budget;
    let near = line.closest_index_for_x(required);
    let minimum = near + usize::from(line.x_for_index(near) < required);
    let tail = tail_start(value, minimum.max(root + 1))?;
    let display = shape(format!("{prefix}{}", &value[tail..]).into());
    *line = display;
    Some(Fold { root, tail })
}

/// A read-only label uses the same component and grapheme boundaries as
/// an unfocused address. Keep the original available to tooltips and UIA.
pub fn display_path(text: SharedString, width: Pixels, window: &gpui::Window) -> SharedString {
    if !text.contains(['\\', '/']) || width <= gpui::px(0.) {
        return text;
    }
    let style = window.text_style();
    let shape = |value: SharedString| {
        let mut run = style.to_run(value.len());
        run.font = gpui::font("Microsoft YaHei UI");
        window
            .text_system()
            .shape_line(value, gpui::px(13.), &[run], None)
    };
    let mut line = shape(text);
    compact(&mut line, width, shape);
    line.text
}

#[cfg(test)]
mod tests {
    use super::{Fold, root_len, tail_start};

    #[test]
    fn drive_and_tail_preserve_hit_positions() {
        let path = r"D:\工作\草图\交付\文件.txt";
        let root = root_len(path);
        let tail = tail_start(path, path.find("草图").unwrap()).unwrap();
        let fold = Fold { root, tail };
        let label = format!("{}…{}", &path[..root], &path[tail..]);
        assert_eq!(label, r"D:\…\交付\文件.txt");
        for (i, _) in label.char_indices().chain([(label.len(), ' ')]) {
            let original = fold.source(i);
            assert!(path.is_char_boundary(original));
            assert_eq!(fold.display(original), i);
        }
        assert_eq!(fold.display(root + 3), root);
        assert_eq!(root_len(r"\\server\share"), 2);
        assert_eq!(root_len("c:/data"), 3);
    }

    #[test]
    fn long_leaf_never_splits_a_character_or_a_combining_mark() {
        let value = "c:/abc📂e\u{301}档案.zip";
        let tail = |i| &value[tail_start(value, i).unwrap()..];
        assert_eq!(tail(value.find('📂').unwrap() + 1), "e\u{301}档案.zip");
        assert_eq!(tail(value.find('\u{301}').unwrap()), "档案.zip");
        assert!(tail_start(value, value.len()).is_none());
    }
}
