"""Exercise the actual pinned GPUI break selection on fixed glyph positions.

The upstream routine is private. Compile its body and word classifier offline
with one-unit glyphs. Font shaping and real panel widths are checked in the
separate window runs. No GPUI source or Cargo cache is modified here.
"""
from pathlib import Path
import subprocess
import tempfile
import unittest

import native_gpui as gpui


def method(source, marker):
    if source.count(marker) != 1:
        raise ValueError("Recheck GPUI wrapping source before running")
    return source[source.index(marker):].split("\n    }\n", 1)[0] + "\n    }\n"


def harness(source):
    layout = (source / "line_layout.rs").read_text(encoding="utf8")
    wrapper = (source / "line_wrapper.rs").read_text(encoding="utf8")
    compute = method(layout, "    fn compute_wrap_boundaries(")
    word = method(wrapper, "    pub(crate) fn is_word_char(")
    return (RUST.replace("/* classifier */", word)
            .replace("/* breaks */", compute.replace("SmallVec<[WrapBoundary; 1]>",
                                                     "Vec<WrapBoundary>")
                    .replace("SmallVec::new()", "Vec::new()")))


RUST = r"""
type Pixels = f32;
fn px(n: f32) -> Pixels { n }
struct Position { x: Pixels }
struct Glyph { index: usize, position: Position }
struct Run { glyphs: Vec<Glyph> }
struct Layout { runs: Vec<Run>, width: Pixels }
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct WrapBoundary { run_ix: usize, glyph_ix: usize }
struct LineWrapper;
impl LineWrapper { /* classifier */ }
impl Layout { /* breaks */ }

fn lines(text: &str, width: usize, limit: Option<usize>) -> Vec<&str> {
    // Alternate runs so a stop and the word before it are in separate runs.
    let runs: Vec<_> = text.char_indices().enumerate().map(|(i, (index, _))|
        Run { glyphs: vec![Glyph { index, position: Position { x: i as f32 } }] }
    ).collect();
    let layout = Layout { width: runs.len() as f32, runs };
    let stops = layout.compute_wrap_boundaries(text, width as f32, limit);
    let mut pos = 0;
    let mut result = Vec::new();
    for stop in stops {
        let end = layout.runs[stop.run_ix].glyphs[stop.glyph_ix].index;
        assert!(end > pos);
        result.push(&text[pos..end]);
        pos = end;
    }
    result.push(&text[pos..]);
    assert_eq!(result.concat(), text);
    result
}

#[test]
fn chinese_closing_marks() {
    for mark in "，。、；：！？…）》〉」』】〕”’％".chars() {
        let text = format!("保留副本{mark}继续");
        let result = lines(&text, 4, None);
        assert_eq!(result[0], "保留副");
        assert!(result[1].starts_with(&format!("本{mark}")));
    }
    assert_eq!(lines("请保存“原包”。", 6, None), ["请保存“原", "包”。"]);
}

#[test]
fn opening_marks_and_mixed_names() {
    for mark in "（《〈「『【〔“‘".chars() {
        let text = format!("打开{mark}归档");
        assert_eq!(lines(&text, 3, None)[0], "打开");
    }
    assert_eq!(lines("解压 zip.001 后", 9, None), ["解压 ", "zip.001 后"]);
    assert_eq!(lines("open zip.001 now", 10, None), ["open ", "zip.001 ", "now"]);
}

#[test]
fn narrow_cells_and_clamp() {
    let text = "检查“内容”。再试";
    assert_eq!(lines(text, 1, None).len(), text.chars().count());
    assert_eq!(lines(text, 3, Some(1)), [text]);
    assert_eq!(lines(text, 3, Some(2)), ["检查", "“内容”。再试"]);
    for width in 1..20 {
        for value in [text, "hello world", "A，。B", "已另存《文件》。再试", "abc.012", ""] {
            assert!(lines(value, width, None).iter().all(|s| s.chars().count() <= width));
        }
    }
}
"""


class Wrapping(unittest.TestCase):
    def test_pinned_layout(self):
        gpui.prepare()
        source = gpui.SOURCE / "src/text_system"
        with tempfile.TemporaryDirectory(prefix="qing-wrap-") as temp:
            root = Path(temp).resolve()
            binary = root / "line-layout-test.exe"
            code = root / "test.rs"
            code.write_text(harness(source), encoding="utf8")
            subprocess.run(["rustc", "--edition=2024", "--test", code, "-o", binary],
                           check=True, cwd=root, timeout=60)
            subprocess.run([binary], check=True, cwd=root, timeout=30)


if __name__ == "__main__":
    unittest.main()
