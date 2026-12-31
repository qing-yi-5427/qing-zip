use super::*;

const TRACK: f32 = 100.;
const RADIUS: f32 = 5.;
const FIRST: u16 = 80;
const LAST: u16 = 256;

fn from_position(x: f32) -> u16 {
    let p = ((x - RADIUS) / (TRACK - RADIUS * 2.)).clamp(0., 1.);
    FIRST + (p * ((LAST - FIRST) / 16) as f32).round() as u16 * 16
}

fn thumb(size: u16) -> f32 {
    (size.clamp(FIRST, LAST) - FIRST) as f32 / (LAST - FIRST) as f32 * (TRACK - RADIUS * 2.)
}

impl Work {
    // Capture before uniform_list applies its ordinary scroll behavior.
    pub(super) fn icon_wheel(&self, id: u64, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let work = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                w.on_mouse_event(move |e: &ScrollWheelEvent, phase, w, cx| {
                    if phase != DispatchPhase::Capture
                        || !bounds.contains(&e.position)
                        || !e.modifiers.control
                        || e.modifiers.alt
                        || e.modifiers.shift
                    {
                        return;
                    }
                    let dy = e.delta.pixel_delta(px(32.)).y;
                    let Some(work) = work.upgrade() else { return };
                    let v = work.read(cx);
                    if dy != px(0.) && v.active == Some(id) && v.columns_interactive() {
                        let step = if dy > px(0.) { 16 } else { -16 };
                        work.update(cx, |v, cx| v.act(Action::ZoomIcons(step), w, cx));
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    pub(in crate::app) fn icon_zoom(&self, tab: &Tab, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let id = tab.id;
        let value = tab.icon_size;
        let at = thumb(value);
        let work = cx.weak_entity();
        let track = row()
            .id("icon-size")
            .relative()
            .cursor_pointer()
            .flex_none()
            .w(px(TRACK))
            .h(px(24.))
            .child(
                row().w_full().h(px(3.)).rounded(px(2.)).bg(t.edge).child(
                    div()
                        .h_full()
                        .w(px(at + RADIUS))
                        .rounded(px(2.))
                        .bg(t.accent),
                ),
            )
            .child(
                div()
                    .absolute()
                    .left(px(at))
                    .top(px(12. - RADIUS))
                    .size(px(RADIUS * 2.))
                    .rounded_full()
                    .bg(t.accent),
            )
            .child(
                self.ax
                    .text(format!("图标大小 {value} 像素"), accesskit::Role::Label),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        let start = work.clone();
                        w.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                            if phase != DispatchPhase::Capture
                                || e.button != MouseButton::Left
                                || !bounds.contains(&e.position)
                            {
                                return;
                            }
                            let Some(work) = start.upgrade() else { return };
                            if !work.read(cx).columns_interactive() {
                                return;
                            }
                            work.update(cx, |v, cx| {
                                if let Some(tab) = v.tab_mut().filter(|t| t.id == id && t.icons) {
                                    tab.viewport.zooming = Some(tab.icon_size);
                                    tab.icon_size =
                                        from_position((e.position.x - bounds.left()).into());
                                    cx.stop_propagation();
                                    cx.notify();
                                }
                            });
                        });
                        let motion = work.clone();
                        w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            let Some(work) = motion.upgrade() else { return };
                            if !work
                                .read(cx)
                                .tab()
                                .is_some_and(|t| t.id == id && t.viewport.zooming.is_some())
                            {
                                return;
                            }
                            work.update(cx, |v, cx| {
                                let keep = e.pressed_button == Some(MouseButton::Left)
                                    && v.columns_interactive();
                                let Some(tab) = v.tab_mut() else { return };
                                let size = if keep {
                                    from_position((e.position.x - bounds.left()).into())
                                } else {
                                    tab.viewport.zooming.take().unwrap_or(tab.icon_size)
                                };
                                if tab.icon_size != size {
                                    tab.icon_size = size;
                                    cx.notify();
                                }
                                cx.stop_propagation();
                            });
                        });
                        w.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                            if phase != DispatchPhase::Capture || e.button != MouseButton::Left {
                                return;
                            }
                            let Some(work) = work.upgrade() else { return };
                            if !work
                                .read(cx)
                                .tab()
                                .is_some_and(|t| t.id == id && t.viewport.zooming.is_some())
                            {
                                return;
                            }
                            work.update(cx, |v, cx| {
                                let keep = v.columns_interactive();
                                if let Some(tab) = v.tab_mut()
                                    && let Some(old) = tab.viewport.zooming.take()
                                {
                                    if keep {
                                        v.prefs.icon_size = tab.icon_size;
                                        v.save();
                                    } else {
                                        tab.icon_size = old;
                                    }
                                    cx.stop_propagation();
                                    cx.notify();
                                }
                            });
                        });
                    },
                )
                .absolute()
                .inset_0(),
            );
        row()
            .flex_none()
            .gap(px(3.))
            .child(
                self.plain(cx, Action::ZoomIcons(-16), "min", "")
                    .size(px(24.)),
            )
            .child(track)
            .child(
                self.plain(cx, Action::ZoomIcons(16), "plus", "")
                    .size(px(24.)),
            )
            .child(sub(format!("{value} px"), t).w(px(44.)).text_right())
    }
}

#[cfg(test)]
mod tests {
    use super::{FIRST, LAST, RADIUS, from_position, thumb};
    #[test]
    fn every_icon_size_can_be_set_and_restored_from_its_thumb() {
        assert_eq!(from_position(-42.), FIRST);
        assert_eq!(from_position(190.), LAST);
        for size in (FIRST..=LAST).step_by(16) {
            assert_eq!(from_position(thumb(size) + RADIUS), size);
        }
    }
}
