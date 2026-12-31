//! Keep the parent link separate from the command list. Home and End
//! always address real entries, even when the child needs a scrollbar.
use super::*;

impl Work {
    fn back_header(&self, id: u64, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.t;
        row()
            .id("menu-back")
            .relative()
            .h(px(32.))
            .w_full()
            .flex_none()
            .rounded(px(5.))
            .px(px(9.))
            .gap(px(9.))
            .cursor_pointer()
            .hover(move |s| s.bg(t.hover))
            .child(icon("left", 16., t.muted))
            .child(label("返回上一级", t.ink).flex_1())
            .child(sub("Esc", t))
            .child(self.ax.target_as(
                "返回上一级".into(),
                Action::MenuBack(id),
                false,
                accesskit::Role::Button,
            ))
            .on_click(cx.listener(move |v, _, w, cx| {
                cx.stop_propagation();
                v.act(Action::MenuBack(id), w, cx);
            }))
    }

    pub(in crate::app) fn draw_menu(&self, p: &Popup, cx: &mut Context<Self>) -> Stateful<Div> {
        self.ax.scope(u64::MAX - 1);
        let t = self.t;
        let page = &p.levels.current;
        let id = p.levels.id;
        let nested = p.levels.nested();
        // Include one logical pixel on either side for fractional-DPI rounding.
        let natural = 16.
            + if nested { 39. } else { 0. }
            + page
                .entries
                .iter()
                .map(|i| if i.divider { 39. } else { 32. })
                .sum::<f32>();
        let geometry::Layout {
            left,
            top,
            width,
            height,
            overflow,
        } = geometry::place(
            (self.width, self.height),
            p.anchor,
            p.trigger,
            p.align_right,
            natural,
        );
        let mut content = col()
            .id("menu-list")
            .size_full()
            .when(overflow, |e| e.pr(px(10.)));
        for (i, item) in page.entries.iter().enumerate() {
            let action = Action::MenuItem(id, i);
            let color = if matches!(item.action, Action::Delete | Action::Recycle) {
                t.red
            } else {
                t.ink
            };
            let checked = item.check == Some(true);
            let sym = if checked { "check" } else { item.symbol };
            let focused = page.cursor == Some(i);
            let accessible = match &item.source {
                Some(source) => format!("{}  —  {source}", item.name),
                None => item.name.clone(),
            };
            let entry = row()
                .id(("entry", i))
                .relative()
                .flex_none()
                .w_full()
                .h(px(32.))
                .rounded(px(5.))
                .px(px(9.))
                .gap(px(9.))
                .cursor_pointer()
                .hover(move |s| s.bg(t.hover))
                .when(focused, |e| e.bg(t.tint))
                .child(row().w(px(17.)).flex_none().when(!sym.is_empty(), |e| {
                    e.child(icon(sym, 16., if checked { t.accent } else { color }))
                }))
                .when_some(item.source.as_ref(), |e, path| {
                    let text: SharedString = path.clone().into();
                    e.tooltip(move |_, cx| cx.new(|_| actions::Hint(text.clone(), t)).into())
                })
                .child(label(item.name.clone(), color).flex_1())
                .when_some(item.source.as_ref(), |e, source| {
                    let parent = std::path::Path::new(source)
                        .parent()
                        .and_then(|p| p.file_name())
                        .unwrap_or_default()
                        .to_string_lossy();
                    e.child(sub(parent.into_owned(), t).max_w(px(76.)).truncate())
                })
                .child(sub(item.hint, t).flex_none())
                .child(
                    self.ax
                        .menu_item(accessible, action.clone(), focused, item.check),
                )
                .on_click(cx.listener(move |v, _, w, cx| {
                    cx.stop_propagation();
                    v.act(action.clone(), w, cx);
                }));
            content = content.child(
                col()
                    .flex_none()
                    .when(item.divider, |e| e.child(divider(t).my(px(3.))))
                    .child(entry),
            );
        }
        div()
            .id("menu-layer")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, w, cx| {
                    cx.stop_propagation();
                    v.act(Action::Hide, w, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, _, w, cx| {
                    cx.stop_propagation();
                    v.act(Action::Hide, w, cx);
                }),
            )
            .child(
                col()
                    .id(("menu", id))
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .p(px(6.))
                    .rounded(px(10.))
                    .shadow_lg()
                    .bg(t.bg)
                    .border_1()
                    .border_color(t.line)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .when(nested, |menu| {
                        menu.child(self.back_header(id, cx))
                            .child(divider(t).my(px(3.)))
                    })
                    .child(if overflow {
                        page.scroll.wrap("menu-area", content, t, cx).flex_1()
                    } else {
                        content
                    }),
            )
    }
}
