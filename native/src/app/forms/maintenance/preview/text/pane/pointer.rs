//! Mouse capture belongs to the visible document only. Dragging beyond
//! either edge advances at a time-based speed until release or the end.
use super::*;

fn speed(bounds: Bounds<Pixels>, at: Point<Pixels>) -> f32 {
    let beyond = f32::from(at.y - at.y.clamp(bounds.top(), bounds.bottom()));
    if beyond == 0. {
        return 0.;
    }
    beyond.signum() * (120. + 12. * beyond.abs()).min(1800.)
}

impl TextPane {
    fn hit(&self, area: &ScrollHandle, at: Point<Pixels>, w: &Window) -> (usize, usize) {
        let bounds = area.bounds();
        let y = (at.y - bounds.top()).clamp(px(0.), (bounds.size.height - px(0.5)).max(px(0.)));
        let row = ((f32::from(y - area.offset().y) / ROW) as usize).min(self.view.len() - 1);
        let x = at.x - bounds.left() - px(PAD);
        let i = self.shape(row, w).closest_index_for_x(x);
        (row, self.view.source_offset(row, i))
    }

    pub(in crate::app::forms) fn end_drag(&mut self) {
        self.selection.release();
        self.drag_at = None;
        self.last_tick = None;
    }

    fn drag_text(&mut self, area: &ScrollHandle, at: Point<Pixels>, w: &Window) -> bool {
        let old = (self.selection.span(), self.trailing);
        let (row, byte) = self.hit(area, at, w);
        self.drag_at = Some(at);
        self.selection.drag_to(byte);
        self.at_end(row);
        old != (self.selection.span(), self.trailing)
    }
}

impl Work {
    pub(super) fn press_text(
        &mut self,
        scope: u64,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((scroll, pane)) = self.text_target(scope) else {
            return;
        };
        let area = &scroll.0.borrow().base_handle;
        let (row, byte) = pane.hit(area, e.position, w);
        let span = match e.click_count {
            2 => pane.view.word_at(row, byte),
            3.. => pane.view.bytes_in(row),
            _ => byte..byte,
        };
        pane.end_drag();
        pane.selection.press(span, e.modifiers.shift);
        pane.at_end(row);
        pane.drag_at = Some(e.position);
        w.focus(&pane.focus);
        cx.stop_propagation();
        cx.notify();
    }

    fn scroll_text(scope: u64, w: &Window, cx: &Context<Self>) {
        let handle = cx.weak_entity();
        w.on_next_frame(move |w, cx| {
            let _ = handle.update(cx, |v, cx| {
                let Some((scroll, pane)) = v.text_target(scope) else {
                    return;
                };
                let (Some(last), Some(at)) = (pane.last_tick.take(), pane.drag_at) else {
                    return;
                };
                if !pane.focus.is_focused(w) {
                    pane.end_drag();
                    return;
                }
                let area = &scroll.0.borrow().base_handle;
                let velocity = speed(area.bounds(), at);
                let now = Instant::now();
                let elapsed = now.duration_since(last).as_secs_f32().min(0.05);
                let y = area.offset().y;
                let max = area.max_offset().height.max(px(0.));
                let next = (y - px(velocity * elapsed)).clamp(-max, px(0.));
                if y != next {
                    area.set_offset(point(area.offset().x, next));
                    pane.drag_text(area, at, w);
                    pane.last_tick = Some(now);
                    Self::scroll_text(scope, w, cx);
                    cx.notify();
                }
            });
        });
    }

    pub(super) fn text_capture(scope: u64, cx: &Context<Self>) -> impl IntoElement + use<> {
        let handle = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, _, w, _| {
                let motion = handle.clone();
                w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = motion.update(cx, |v, cx| {
                        let Some((scroll, pane)) = v.text_target(scope) else {
                            return;
                        };
                        if !pane.selection.dragging() {
                            return;
                        }
                        if e.pressed_button != Some(MouseButton::Left) || !pane.focus.is_focused(w)
                        {
                            pane.end_drag();
                            return;
                        }
                        let area = &scroll.0.borrow().base_handle;
                        if pane.drag_text(area, e.position, w) {
                            cx.notify();
                        }
                        if speed(area.bounds(), e.position) != 0. && pane.last_tick.is_none() {
                            pane.last_tick = Some(Instant::now());
                            Self::scroll_text(scope, w, cx);
                            cx.notify();
                        }
                        cx.stop_propagation();
                    });
                });
                w.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || e.button != MouseButton::Left {
                        return;
                    }
                    let _ = handle.update(cx, |v, cx| {
                        if let Some((_, pane)) = v.text_target(scope)
                            && pane.selection.dragging()
                        {
                            pane.end_drag();
                            cx.stop_propagation();
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests {
    use super::speed;
    use gpui::{Bounds, point, px, size};

    #[test]
    fn edge_velocity_stops_inside_and_is_symmetric_and_bounded_outside() {
        let view = Bounds::new(point(px(100.), px(100.)), size(px(400.), px(100.)));
        let v = |y| speed(view, point(px(130.), px(y)));
        assert_eq!(v(100.), 0.);
        assert_eq!(v(180.), 0.);
        assert_eq!(v(200.), 0.);
        assert!(v(40.) < v(80.) && v(80.) < 0.);
        assert_eq!(v(40.), -v(260.));
        assert_eq!(v(-9999.), -1800.);
        assert_eq!(v(9999.), 1800.);
    }
}
