use super::*;
use std::{cell::Cell, rc::Rc};

fn thumb(track: f32, max: f32) -> Option<f32> {
    // GPUI rounds the flex layout and the scroll extent independently.
    // At fractional DPI an exactly fitting sheet can report subpixel
    // overflow. Don't paint or capture a second, full-height scrollbar.
    if !track.is_finite() || !max.is_finite() || track <= 28. || max <= 1. {
        return None;
    }
    Some((track * track / (track + max)).max(28.).min(track))
}

/// Reveal the nearest clipped edge. A row already in view keeps its position.
pub fn reveal_row(handle: &UniformListScrollHandle, index: usize, height: f32) {
    let top = -handle.0.borrow().base_handle.offset().y;
    let strategy = if px(height) * index < top {
        ScrollStrategy::Top
    } else {
        ScrollStrategy::Bottom
    };
    handle.scroll_to_item(index, strategy)
}

/// Viewport-only scrollbar. Capture on the window during a drag so moving
/// horizontally outside the narrow track does not drop the gesture.
pub fn scrollbar<V: 'static>(
    state: &Rc<Cell<Option<f32>>>,
    list: UniformListScrollHandle,
    t: Palette,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    mount(state, list.0.borrow().base_handle.clone(), t, cx)
}

/// A scroll handle and pointer capture belong to the same viewport. Never
/// share them with the archive underneath a modal or another tab.
#[derive(Default, Clone)]
pub struct ScrollArea {
    pub handle: ScrollHandle,
    drag: Rc<Cell<Option<f32>>>,
}

fn key_position(key: &str, top: f32, viewport: f32, limit: f32) -> Option<f32> {
    if !viewport.is_finite() || !limit.is_finite() || limit <= 1. || viewport <= 0. {
        return None;
    }
    // Keep a line in view at page boundaries for continuous reading.
    let line = 36_f32.min(viewport);
    let page = (viewport - line).max(line);
    let target = match key {
        "home" => 0.,
        "end" => limit,
        "up" => top - line,
        "down" => top + line,
        "pageup" => top - page,
        "pagedown" => top + page,
        _ => return None,
    };
    Some(target.clamp(0., limit))
}

impl ScrollArea {
    /// Only after editors, previews and selection tables decline the key.
    pub fn scroll_key(&self, key: &str) -> bool {
        let pos = self.handle.offset();
        let Some(top) = key_position(
            key,
            -f32::from(pos.y),
            self.handle.bounds().size.height.into(),
            self.handle.max_offset().height.into(),
        ) else {
            return false;
        };
        self.handle.set_offset(point(pos.x, px(-top)));
        true
    }

    pub fn wrap<V: 'static>(
        &self,
        id: impl Into<ElementId>,
        content: Stateful<Div>,
        t: Palette,
        cx: &mut Context<V>,
    ) -> Stateful<Div> {
        col()
            .id(id)
            .relative()
            .w_full()
            .min_h_0()
            .child(content.track_scroll(&self.handle).overflow_y_scroll())
            .child(mount(&self.drag, self.handle.clone(), t, cx))
    }
    pub fn list<V: 'static>(
        &self,
        id: impl Into<ElementId>,
        content: impl IntoElement,
        list: UniformListScrollHandle,
        t: Palette,
        cx: &mut Context<V>,
    ) -> Stateful<Div> {
        col()
            .id(id)
            .relative()
            .w_full()
            .min_h_0()
            .child(content)
            .child(scrollbar(&self.drag, list, t, cx))
    }
}

fn mount<V: 'static>(
    state: &Rc<Cell<Option<f32>>>,
    scroll: ScrollHandle,
    t: Palette,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let drag = state.clone();
    let paint = scroll.clone();
    let held = drag.clone();
    let start = scroll.clone();
    let down = drag.clone();

    div()
        .id("archive-scroll")
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .w(px(12.))
        .child(
            canvas(
                |_, _, _| (),
                move |b, _, w, _| {
                    let release = drag.clone();
                    w.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                        if phase == DispatchPhase::Capture
                            && e.button == MouseButton::Left
                            && release.take().is_some()
                        {
                            cx.stop_propagation();
                            w.refresh();
                        }
                    });
                    w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let Some(offset) = drag.get() else { return };
                        if e.pressed_button != Some(MouseButton::Left) {
                            drag.set(None);
                            return;
                        }
                        let max = f32::from(scroll.max_offset().height);
                        let track = f32::from(scroll.bounds().size.height);
                        let Some(h) = thumb(track, max) else {
                            drag.set(None);
                            return;
                        };
                        let y = f32::from(e.position.y - scroll.bounds().top()) - offset;
                        let portion = y / (track - h).max(1.);
                        scroll
                            .set_offset(point(scroll.offset().x, px(-max * portion.clamp(0., 1.))));
                        cx.stop_propagation();
                        w.refresh();
                    });
                    let max = f32::from(paint.max_offset().height);
                    let viewport = paint.bounds();
                    let track = f32::from(viewport.size.height);
                    let Some(h) = thumb(track, max) else {
                        held.set(None);
                        return;
                    };
                    let y = (-f32::from(paint.offset().y) / max).clamp(0., 1.) * (track - h);
                    let area = Bounds::new(
                        point(b.left() + px(3.), viewport.top() + px(y)),
                        size(px(6.), px(h)),
                    );
                    w.paint_quad(
                        fill(
                            area,
                            t.muted
                                .opacity(if held.get().is_some() { 0.85 } else { 0.48 }),
                        )
                        .corner_radii(px(4.)),
                    );
                },
            )
            .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |_, e: &MouseDownEvent, _, cx| {
                let max = f32::from(start.max_offset().height);
                let track = f32::from(start.bounds().size.height);
                let Some(h) = thumb(track, max) else {
                    return;
                };
                let y = f32::from(e.position.y - start.bounds().top());
                if y < 0. || y > track {
                    return;
                }
                cx.stop_propagation();
                let off = -f32::from(start.offset().y);
                let inside = y - off / max * (track - h);
                if (0.0..=h).contains(&inside) {
                    down.set(Some(inside));
                } else {
                    let new = if inside < 0. {
                        off - track * 0.92
                    } else {
                        off + track * 0.92
                    };
                    start.set_offset(point(start.offset().x, px(-new.clamp(0., max))));
                }
                cx.notify();
            }),
        )
}

#[cfg(test)]
mod tests {
    use super::{key_position, thumb};

    #[test]
    fn reading_keys_leave_context_and_stop_at_both_edges() {
        let read = |key, top| key_position(key, top, 280., 600.);
        assert_eq!(read("end", 12.), Some(600.));
        assert_eq!(read("home", 500.), Some(0.));
        assert_eq!(read("down", 589.), Some(600.));
        assert_eq!(read("up", 12.), Some(0.));
        assert_eq!(read("pagedown", 100.), Some(344.));
        assert_eq!(read("pageup", 344.), Some(100.));
        assert_eq!(key_position("pagedown", 0., 28., 90.), Some(28.));
        assert_eq!(key_position("up", 0., 200., 0.4), None);
        assert_eq!(read("enter", 50.), None);
    }

    #[test]
    fn fractional_layout_overflow_is_not_a_second_scrollbar() {
        for max in [-1., 0., f32::EPSILON, 2. / 3., 1., f32::NAN] {
            assert_eq!(thumb(440., max), None);
        }
        assert_eq!(thumb(28., 300.), None);
        assert!(thumb(440., 2.).is_some_and(|h| h < 440.));
        assert_eq!(thumb(440., 440.), Some(220.));
        assert_eq!(thumb(440., 4_400_000.), Some(28.));
    }
}
