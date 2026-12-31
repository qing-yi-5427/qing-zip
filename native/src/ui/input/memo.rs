//! Multiline editing shares the UTF-8 buffer, undo history and Windows input
//! handler with regular fields. Only visible visual rows keep shaped lines.
use super::*;
use std::ops::Range;
mod layout;
pub(super) use layout::accepted;
use layout::row_at;

const HEIGHT: f32 = 22.;
const ROWS: usize = 6;
pub(super) const CANVAS: f32 = HEIGHT * ROWS as f32;

#[derive(Default)]
pub(super) struct Memo {
    rows: Vec<Range<usize>>,
    bounds: Option<Bounds<Pixels>>,
    metrics: Option<(Pixels, Pixels)>,
    visible: Vec<ShapedLine>,
    first: usize,
    remainder: f32,
    reveal: bool,
    trailing: bool,
    desired_x: Option<Pixels>,
}

fn run(window: &Window, len: usize, color: Hsla) -> TextRun {
    TextRun {
        len,
        font: window.text_style().font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

fn shape(window: &Window, value: &str, color: Hsla, size: Pixels) -> ShapedLine {
    window.text_system().shape_line(
        value.to_owned().into(),
        size,
        &[run(window, value.len(), color)],
        None,
    )
}

impl Memo {
    pub(super) fn edited(&mut self) {
        self.metrics = None;
        self.visible.clear();
        self.follow(false);
    }

    pub(super) fn follow(&mut self, trailing: bool) {
        self.reveal = true;
        self.trailing = trailing;
        self.desired_x = None;
    }

    fn ensure(&mut self, b: &Buffer, window: &Window, ink: Hsla) -> Pixels {
        let font = window.text_style().font_size.to_pixels(window.rem_size());
        let width = self
            .bounds
            .map_or(px(360.), |b| (b.size.width - px(8.)).max(px(1.)));
        if self.metrics == Some((font, width)) {
            return font;
        }
        self.metrics = Some((font, width));
        self.reveal = true;
        self.rows = layout::lines(&b.text, |text, stops| {
            if font * 2. * text.len() < width {
                return;
            }
            let runs = [run(window, text.len(), ink)];
            let Ok(lines) = window.text_system().shape_text(
                text.to_owned().into(),
                font,
                &runs,
                Some(width),
                None,
            ) else {
                return;
            };
            if let Some(line) = lines.first() {
                for bound in line.wrap_boundaries() {
                    let glyph = &line.runs()[bound.run_ix].glyphs[bound.glyph_ix];
                    stops.push(glyph.index);
                }
            }
        });
        font
    }

    pub(super) fn wheel(&mut self, dy: Pixels) -> bool {
        let max = self.rows.len().saturating_sub(ROWS);
        if dy == px(0.) || dy > px(0.) && self.first == 0 || dy < px(0.) && self.first >= max {
            return false;
        }
        self.remainder -= f32::from(dy) / HEIGHT;
        let steps = self.remainder.trunc() as isize;
        self.remainder -= steps as f32;
        self.first = self.first.saturating_add_signed(steps).min(max);
        self.reveal = false;
        true
    }

    pub(super) fn navigate(
        &mut self,
        b: &mut Buffer,
        key: &str,
        m: Modifiers,
        w: &Window,
        ink: Hsla,
    ) {
        let font = self.ensure(b, w, ink);
        let i = row_at(&self.rows, b.head, self.trailing);
        let row = &self.rows[i];
        self.reveal = true;
        if matches!(key, "home" | "end") {
            self.desired_x = None;
            self.trailing = key == "end";
            b.move_to(if self.trailing { row.end } else { row.start }, m.shift);
            return;
        }
        let offset = if matches!(key, "pageup" | "pagedown") {
            ROWS - 1
        } else {
            1
        };
        let target = if matches!(key, "up" | "pageup") {
            i.saturating_sub(offset)
        } else {
            (i + offset).min(self.rows.len() - 1)
        };
        let x = *self.desired_x.get_or_insert_with(|| {
            let line = shape(w, &b.text[row.clone()], ink, font);
            line.x_for_index(b.head.min(row.end) - row.start)
        });
        let row = &self.rows[target];
        let line = shape(w, &b.text[row.clone()], ink, font);
        let next = (row.start + line.closest_index_for_x(x)).min(row.end);
        self.trailing = next == row.end;
        b.move_to(next, m.shift);
    }

    pub(super) fn hit(&self, position: Point<Pixels>, text_len: usize) -> (usize, bool) {
        let Some(bounds) = self.bounds else {
            return (0, false);
        };
        let row = ((position.y - bounds.top()) / px(HEIGHT)).floor() as usize;
        let visible = row.min(self.visible.len().saturating_sub(1));
        let Some(range) = self.rows.get(self.first + visible) else {
            return (text_len, false);
        };
        let Some(line) = self.visible.get(visible) else {
            return (text_len, false);
        };
        let byte =
            (range.start + line.closest_index_for_x(position.x - bounds.left())).min(range.end);
        (byte, byte == range.end)
    }

    pub(super) fn contains(&self, position: Point<Pixels>) -> bool {
        self.bounds.is_some_and(|b| b.localize(&position).is_some())
    }

    pub(super) fn rect(&self, bytes: Range<usize>) -> Option<Bounds<Pixels>> {
        let area = self.bounds?;
        let row = row_at(&self.rows, bytes.start, self.trailing);
        let visible = row.checked_sub(self.first)?;
        let line = self.visible.get(visible)?;
        let r = &self.rows[row];
        let x = |i: usize| area.left() + line.x_for_index(i.clamp(r.start, r.end) - r.start);
        let y = area.top() + px(HEIGHT) * visible;
        Some(Bounds::from_corners(
            point(x(bytes.start), y),
            point(x(bytes.end), y + px(HEIGHT)),
        ))
    }
}

impl Field {
    pub(super) fn paint_memo(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(memo) = &mut self.memo else { return };
        let active = self.focus.is_focused(window);
        let t = self.colors;
        let b = &self.buffer;
        let selection = b.range();
        memo.bounds = Some(bounds);
        let font = memo.ensure(b, window, t.ink);
        let cursor = row_at(&memo.rows, b.head, memo.trailing);
        if memo.reveal {
            memo.first = memo
                .first
                .min(cursor)
                .max((cursor + 1).saturating_sub(ROWS));
            memo.reveal = false;
        }
        memo.first = memo.first.min(memo.rows.len().saturating_sub(ROWS));
        memo.visible.clear();
        window.handle_input(
            &self.focus,
            ElementInputHandler::new(bounds, cx.entity()),
            cx,
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (i, row) in memo.rows.iter().enumerate().skip(memo.first).take(ROWS) {
                let origin = point(bounds.left(), bounds.top() + px(HEIGHT) * (i - memo.first));
                let line = shape(window, &b.text[row.clone()], t.ink, font);
                let x = |byte: usize| line.x_for_index(byte.clamp(row.start, row.end) - row.start);
                if active
                    && !selection.is_empty()
                    && selection.start <= row.end
                    && selection.end > row.start
                {
                    let a = x(selection.start);
                    let end = x(selection.end)
                        + if selection.end > row.end {
                            px(4.)
                        } else {
                            px(0.)
                        };
                    window.paint_quad(fill(
                        Bounds::new(
                            origin + point(a, px(0.)),
                            size((end - a).max(px(0.)), px(HEIGHT)),
                        ),
                        t.selection,
                    ));
                }
                if b.text.is_empty() {
                    let hint = shape(window, &self.hint, t.muted, font);
                    let _ = hint.paint(origin, px(HEIGHT), window, cx);
                } else {
                    let _ = line.paint(origin, px(HEIGHT), window, cx);
                }
                if let Some(mark) = &b.mark
                    && mark.start < row.end
                    && mark.end > row.start
                {
                    let a = x(mark.start);
                    window.paint_quad(fill(
                        Bounds::new(
                            origin + point(a, px(HEIGHT - 2.)),
                            size((x(mark.end) - a).max(px(0.)), px(1.)),
                        ),
                        t.accent,
                    ));
                }
                if active && i == cursor && selection.is_empty() && window.is_window_active() {
                    window.paint_quad(fill(
                        Bounds::new(
                            origin + point(x(b.head), px(2.)),
                            size(px(1.4), px(HEIGHT - 4.)),
                        ),
                        t.accent,
                    ));
                }
                memo.visible.push(line);
            }
            if memo.rows.len() > ROWS {
                let height = (CANVAS * ROWS as f32 / memo.rows.len() as f32).max(12.);
                let y = (CANVAS - height) * memo.first as f32 / (memo.rows.len() - ROWS) as f32;
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.right() - px(3.), bounds.top() + px(y)),
                        size(px(2.), px(height)),
                    ),
                    t.muted,
                ));
            }
        });
    }
}
