use super::*;
use std::ops::Range;

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = self.buffer.native(range);
        *actual = Some(self.buffer.units(r.clone()));
        let s = &self.buffer.text[r];
        Some(if self.private {
            "•".repeat(s.encode_utf16().count())
        } else {
            s.to_owned()
        })
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.buffer.units(self.buffer.range()),
            reversed: self.buffer.head < self.buffer.anchor,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.buffer.mark.clone().map(|r| self.buffer.units(r))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.buffer.mark.take().is_some() {
            self.changed(cx);
        }
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        s: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.accept(s, false, range.clone(), cx) else {
            return;
        };
        self.snapshot();
        self.buffer.replace(range, s, false, None);
        self.changed(cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        s: &str,
        selection: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.accept(s, false, range.clone(), cx) else {
            return;
        };
        self.snapshot();
        self.buffer.replace(range, s, true, selection);
        self.invalidate_layout();
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let r = self.buffer.native(range);
        if let Some(memo) = &self.memo {
            return memo.rect(r);
        }
        let (line, _) = self.last.as_ref()?;
        let x = |i| {
            let displayed = self.fold.map_or_else(
                || self.buffer.displayed(i, self.masked),
                |fold| fold.display(i),
            );
            (bounds.left() + line.x_for_index(displayed) - self.offset)
                .max(bounds.left())
                .min(bounds.right())
        };
        Some(Bounds::from_corners(
            point(x(r.start), bounds.top()),
            point(x(r.end), bounds.bottom()),
        ))
    }
    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if let Some(memo) = &self.memo {
            if !memo.contains(position) {
                return None;
            }
        } else {
            self.last.as_ref()?.1.localize(&position)?;
        }
        Some(self.buffer.utf16(self.position(position).0))
    }
}
