use super::*;
use layout::{Drag, Resize, Track};

/// Bind a heading to the tab and archive listing that displayed it.
/// Its UIA identity stays stable while projections of that listing compose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) struct SortHeader {
    tab: u64,
    listing: u64,
    stale: bool,
    key: Column,
}

impl SortHeader {
    fn new(tab: &Tab, key: Column) -> Self {
        Self {
            tab: tab.id,
            listing: tab.listing_epoch,
            stale: tab.stale,
            key,
        }
    }

    pub(in crate::app) fn resolve(self, work: &Work) -> Option<Nav> {
        let tab = work.tab()?;
        if !work.columns_interactive() || work.drag.active() || tab.icons {
            return None;
        }
        self.resolve_for(Self::new(tab, self.key), &work.prefs.columns)
    }

    fn resolve_for(self, current: Self, columns: &Value) -> Option<Nav> {
        // Refresh reserves its epoch when submitted. The old, stale list and
        // the new result can therefore share the epoch, but never a header.
        if self != current {
            return None;
        }
        qing_model::columns(columns)
            .iter()
            .any(|spec| spec.id == self.key && spec.visible)
            .then_some(Nav::Sort(self.key))
    }
}

impl Work {
    pub(super) fn column_edge(
        &self,
        spec: ColumnSpec,
        name: Option<u16>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.t;
        row()
            .id(("column-width", spec.id as usize))
            .absolute()
            .right_0()
            .top_0()
            .bottom_0()
            .w(px(8.))
            .justify_center()
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(move |e| e.bg(t.selection))
            .child(div().w(px(1.)).h(px(15.)).bg(t.line))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if let Some(tab) = v.tab() {
                        tab.horizontal.drag.set(Some(Drag::Width(Resize {
                            key: spec.id,
                            start_x: e.position.x.into(),
                            initial: spec.width,
                            width: spec.width,
                            fitted_name: if v.prefs.fit_columns { name } else { None },
                        })));
                    }
                }),
            )
            .on_click(|_, _, cx| cx.stop_propagation())
    }

    pub(super) fn horizontal_bar(&self, track: Track, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let x = self.width - self.body_width() + track.start;
        let thumb = track.thumb();
        let at = track.position();
        row()
            .w_full()
            .h(px(14.))
            .flex_none()
            .pl(px(track.start))
            .pr(px(8.))
            .child(
                row()
                    .id("column-scroll")
                    .flex_1()
                    .h_full()
                    .rounded(px(5.))
                    .hover(move |e| e.bg(t.surface))
                    .child(
                        div()
                            .h(px(6.))
                            .ml(px(at))
                            .w(px(thumb))
                            .rounded(px(4.))
                            .bg(t.muted.opacity(0.55)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                            let Some(tab) = v.tab() else { return };
                            let inside = f32::from(e.position.x) - x - at;
                            if (0.0..=thumb).contains(&inside) {
                                tab.horizontal.drag.set(Some(Drag::Scroll { grab: inside }));
                            } else {
                                let delta = track.width * if inside < 0. { -0.92 } else { 0.92 };
                                tab.horizontal
                                    .offset
                                    .set((track.offset + delta).clamp(0., track.max));
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }),
                    ),
            )
    }

    /// Mouse capture is scoped to the current tab. Store the width only once
    /// after release, not in every frame of a drag.
    pub(super) fn column_events(
        &self,
        tab_id: u64,
        track: Track,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let handle = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let motion = handle.clone();
                w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let Some(work) = motion.upgrade() else { return };
                    let v = work.read(cx);
                    let Some(tab) = v.tab().filter(|t| t.id == tab_id) else {
                        return;
                    };
                    let state = &tab.horizontal;
                    let Some(drag) = state.drag.get() else { return };
                    if e.pressed_button != Some(MouseButton::Left) || !v.columns_interactive() {
                        state.cancel();
                    } else {
                        let x = f32::from(e.position.x);
                        match drag {
                            Drag::Width(resize) => state.drag.set(Some(Drag::Width(resize.at(x)))),
                            Drag::Scroll { grab } => state
                                .offset
                                .set(track.scrolled(x - f32::from(bounds.left()), grab)),
                        }
                        cx.stop_propagation();
                    }
                    cx.notify(work.entity_id());
                });

                let wheel = handle.clone();
                w.on_mouse_event(move |e: &ScrollWheelEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture
                        || track.max == 0.
                        || !bounds.contains(&e.position)
                        || e.modifiers.control
                        || e.modifiers.alt
                    {
                        return;
                    }
                    let d = e.delta.pixel_delta(px(32.));
                    let dx = if e.modifiers.shift && d.x == px(0.) {
                        d.y
                    } else {
                        d.x
                    };
                    if dx == px(0.) {
                        return;
                    }
                    let Some(work) = wheel.upgrade() else { return };
                    let v = work.read(cx);
                    let Some(tab) = v
                        .tab()
                        .filter(|t| t.id == tab_id && v.columns_interactive())
                    else {
                        return;
                    };
                    tab.horizontal
                        .offset
                        .set((tab.horizontal.offset.get() - f32::from(dx)).clamp(0., track.max));
                    cx.stop_propagation();
                    cx.notify(work.entity_id());
                });

                w.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || e.button != MouseButton::Left {
                        return;
                    }
                    let Some(work) = handle.upgrade() else { return };
                    let v = work.read(cx);
                    let Some(tab) = v.tab().filter(|t| t.id == tab_id) else {
                        return;
                    };
                    let Some(drag) = tab.horizontal.drag.take() else {
                        return;
                    };
                    if let Drag::Width(resize) = drag
                        && resize.width != resize.initial
                        && v.columns_interactive()
                    {
                        work.update(cx, |v, cx| {
                            let mut columns = qing_model::columns(&v.prefs.columns);
                            resize.apply(&mut columns);
                            v.prefs.columns = serde_json::to_value(columns).unwrap_or_default();
                            v.prefs.fit_columns = false;
                            v.save();
                            cx.notify();
                        });
                    }
                    cx.stop_propagation();
                    cx.notify(work.entity_id());
                });
            },
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn columns_interactive(&self) -> bool {
        self.browsing()
            && !self.closing
            && self.panel_return.is_none()
            && self.form.is_none()
            && self.popup.is_none()
    }
}
impl Work {
    pub(super) fn headers(&self, tab: &Tab, fields: &Layout, cx: &mut Context<Self>) -> Div {
        let b = tab.browser();
        let t = self.t;

        let state = selection_state(b.selection_len(), b.len());
        let all = state == accesskit::Toggled::True;
        let target = tab.target();
        let action = Action::InView(target, Box::new(selection_toggle(all)));
        let check = row()
            .id("select-all")
            .relative()
            .border_1()
            .border_color(t.accent.opacity(0.))
            .rounded(px(5.))
            .focus(move |s| s.border_color(t.accent))
            .w(px(38.))
            .flex_none()
            .h_full()
            .justify_center()
            .child(if state == accesskit::Toggled::Mixed {
                row()
                    .size(px(15.))
                    .bg(t.fill)
                    .justify_center()
                    .rounded(px(4.))
                    .child(icon("min", 13., t.on_fill))
            } else {
                checkbox(t, all)
            });
        let check = if self.scope_active(0) && !tab.pending && !b.is_empty() {
            let key = action.clone();
            let check = check.cursor_pointer().on_key_down(cx.listener(
                move |v, e: &KeyDownEvent, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        w.prevent_default();
                        if !e.is_held && !e.keystroke.modifiers.modified() && v.scope_active(0) {
                            let focused = w.focused(cx);
                            v.act(key.clone(), w, cx);
                            if let Some(handle) = focused {
                                w.focus(&handle);
                            }
                        }
                    }
                },
            ));
            self.ax
                .control(
                    check,
                    if all { "取消全选" } else { "全选" }.into(),
                    action,
                    state,
                    accesskit::Role::CheckBox,
                    cx,
                )
                .on_click(pointer_click(cx, move |v, _, w, cx| {
                    cx.stop_propagation();
                    if let Some(b) = v.pointer_list(target, false).filter(|b| !b.is_empty()) {
                        let all = b.selection_len() == b.len();
                        v.act(selection_toggle(all), w, cx);
                    }
                }))
        } else {
            check
        };
        let header = row()
            .flex_none()
            .w_full()
            .h(px(34.))
            .bg(t.surface)
            .px(px(8.))
            .child(check)
            .text_size(px(12.))
            .border_b_1()
            .border_color(t.line);
        let name = fields
            .fields
            .iter()
            .find(|s| s.id == Column::Name)
            .map(|s| s.width);
        fields.render(header, |spec| {
            let key = spec.id;
            let sorted = b.column() == key;
            let fg = if sorted { t.ink } else { t.muted };
            let label_text = key.label();
            let heading = SortHeader::new(tab, key);
            row()
                .id(("heading", key as usize))
                .relative()
                .w(px(spec.width as f32))
                .h_full()
                .flex_none()
                .px(px(6.))
                .gap(px(5.))
                .cursor_pointer()
                .overflow_hidden()
                .hover(move |s| s.bg(t.hover))
                .when(matches!(key, Column::Size | Column::PackedSize), |e| {
                    e.justify_end().pr(px(15.))
                })
                .child(label(label_text, fg))
                .when(sorted, |e| {
                    e.child(icon(
                        if b.descending() { "down" } else { "up" },
                        12.,
                        t.accent,
                    ))
                })
                .child(self.column_edge(spec, name, cx))
                .child(self.ax.target(
                    format!("按{label_text}排序"),
                    Action::SortHeader(heading),
                    false,
                ))
                .on_click(cx.listener(move |v, _, w, cx| v.act(Action::SortHeader(heading), w, cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|v, e: &MouseDownEvent, w, cx| {
                        v.menu(Menu::View, e.position, w, cx)
                    }),
                )
        })
    }
}

fn selection_toggle(all: bool) -> Action {
    if all {
        Action::ClearSelection
    } else {
        Action::SelectAll
    }
}

fn selection_state(selected: usize, count: usize) -> accesskit::Toggled {
    if selected == 0 {
        accesskit::Toggled::False
    } else if selected == count {
        accesskit::Toggled::True
    } else {
        accesskit::Toggled::Mixed
    }
}

#[cfg(test)]
mod tests {
    use super::{Column, Nav, SortHeader, Value, selection_state};
    use accesskit::Toggled;

    #[test]
    fn a_heading_belongs_to_one_visible_column_of_one_listing() {
        let header = SortHeader {
            tab: 2,
            listing: 3,
            stale: false,
            key: Column::Size,
        };
        assert_eq!(
            header.resolve_for(header, &Value::Null),
            Some(Nav::Sort(Column::Size))
        );
        for other in [
            SortHeader { tab: 3, ..header },
            SortHeader {
                listing: 4,
                ..header
            },
            SortHeader {
                stale: true,
                ..header
            },
            SortHeader {
                key: Column::Name,
                ..header
            },
        ] {
            assert_eq!(header.resolve_for(other, &Value::Null), None);
            assert_eq!(other.resolve_for(header, &Value::Null), None);
        }
        let hidden = serde_json::json!([{"id":"size","width":120,"visible":false}]);
        assert_eq!(header.resolve_for(header, &hidden), None);
    }

    #[test]
    fn header_matches_visible_selection() {
        assert_eq!(selection_state(0, 0), Toggled::False);
        assert_eq!(selection_state(0, 4), Toggled::False);
        assert_eq!(selection_state(1, 4), Toggled::Mixed);
        assert_eq!(selection_state(4, 4), Toggled::True);
    }
}
