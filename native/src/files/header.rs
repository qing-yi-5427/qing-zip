use super::*;
use render::side;

impl Files {
    pub(super) fn pane_header(&self, i: usize, w: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let pane = &self.panes[i];
        let place = pane.location.as_ref();
        let archive = place.and_then(Place::archive);
        let active = i == self.active;
        let editing_allowed = self.form.is_none() && self.menu.is_none() && !self.busy();
        let cmd = |cmd| Action::Pane(i, cmd);
        let parent = pane.parent_command();
        let parent_label = if self.width >= 960. && matches!(parent, PaneCmd::LeaveArchive(_)) {
            "回到本地"
        } else {
            ""
        };
        let mut tools = row()
            .flex_none()
            .h(px(34.))
            .w_full()
            .gap(px(2.))
            .child(
                label(side(i), if active { t.accent } else { t.secondary })
                    .pl(px(4.))
                    .pr(px(7.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                self.button(cx, cmd(PaneCmd::Back), "back", "", Kind::Plain)
                    .when(!place.is_some_and(Place::can_back), |e| e.opacity(0.4)),
            )
            .child(
                self.button(cx, cmd(PaneCmd::Forward), "forward", "", Kind::Plain)
                    .when(!place.is_some_and(Place::can_forward), |e| e.opacity(0.4)),
            )
            .child(
                self.button(cx, cmd(parent), "parent", parent_label, Kind::Plain)
                    .when(
                        place.is_none_or(|p| p.local().is_some() && p.path().is_empty()),
                        |e| e.opacity(0.4),
                    ),
            )
            .child(self.button(
                cx,
                cmd(PaneCmd::Tree),
                "side",
                "",
                if pane.tree_visible {
                    Kind::Active
                } else {
                    Kind::Plain
                },
            ))
            .child(space());
        if archive.is_some() {
            tools = tools.child(self.button(cx, cmd(PaneCmd::Credentials), "key", "", Kind::Plain));
        }
        if self.width > 900. || archive.is_none() {
            tools =
                tools.child(self.button(cx, cmd(PaneCmd::ChooseFolder), "open", "", Kind::Plain));
        }
        tools = tools
            .child(self.button(cx, cmd(PaneCmd::ChooseArchive), "archive", "", Kind::Plain))
            .child(self.button(
                cx,
                cmd(PaneCmd::Find),
                "search",
                "",
                if pane.search_visible {
                    Kind::Active
                } else {
                    Kind::Plain
                },
            ))
            .child(self.button(cx, Action::Menu(Menu::Pane(i)), "more", "", Kind::Plain));
        let mut address = row()
            .relative()
            .flex_none()
            .w_full()
            .h(px(34.))
            .gap(px(7.))
            .pl(px(10.))
            .pr(px(1.))
            .rounded(px(7.))
            .bg(t.surface)
            .border_1()
            .border_color(if pane.path.read(cx).focused(w) {
                t.accent
            } else {
                t.line
            })
            .child(icon(
                if archive.is_some() {
                    "archive"
                } else {
                    "folder"
                },
                16.,
                if active { t.accent } else { t.secondary },
            ));
        if let Some(archive) = archive {
            let text = place.unwrap().address();
            let hint = SharedString::from(text.clone());
            address = address.child(
                row()
                    .id(("archive-address", i))
                    .relative()
                    .flex_1()
                    .gap(px(5.))
                    .cursor_pointer()
                    .when(editing_allowed, |e| {
                        e.tooltip(move |_, cx| cx.new(|_| AddressHint(hint.clone(), t)).into())
                    })
                    .child(label(place.unwrap().breadcrumb(), t.ink).flex_1())
                    .when(!archive.editable, |e| e.child(sub("只读", t).flex_none()))
                    .child(self.ax.target(text, Action::Menu(Menu::History(i)), false))
                    .on_click(cx.listener(move |v, e: &ClickEvent, w, cx| {
                        cx.stop_propagation();
                        v.popup(Menu::History(i), e.position(), w, cx);
                    })),
            );
        } else {
            let focused = pane.path.read(cx).focused(w);
            let full = place.map(Place::address).unwrap_or_default();
            let hint = SharedString::from(full.clone());
            let label = place.map(Place::breadcrumb).unwrap_or_default();
            address = address.child(
                row()
                    .relative()
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        div()
                            .w_full()
                            .h(px(28.))
                            .when(!focused, |e| e.opacity(0.))
                            .when(editing_allowed, |e| e.child(pane.path.clone())),
                    )
                    .when(!focused, |el| {
                        el.child(
                            row()
                                .id(("local-crumb", i))
                                .absolute()
                                .inset_0()
                                .occlude()
                                .cursor(CursorStyle::IBeam)
                                .when(editing_allowed, |e| {
                                    e.tooltip(move |_, cx| {
                                        cx.new(|_| AddressHint(hint.clone(), t)).into()
                                    })
                                })
                                .child(crate::ui::label(label, t.ink).flex_1())
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    v.act(Action::Pane(i, PaneCmd::Address), w, cx);
                                })),
                        )
                    })
                    .child(self.ax.target_as(
                        format!("{}文件夹路径 {}", side(i), full),
                        cmd(PaneCmd::Address),
                        focused,
                        accesskit::Role::TextInput,
                    )),
            );
        }
        address = address
            .child(
                self.button(cx, Action::Menu(Menu::History(i)), "down", "", Kind::Plain)
                    .size(px(29.)),
            )
            .child(
                if pane.pending {
                    self.button(cx, cmd(PaneCmd::Stop), "close", "", Kind::Plain)
                } else {
                    self.button(cx, cmd(PaneCmd::Refresh), "refresh", "", Kind::Plain)
                }
                .size(px(29.)),
            );
        let mut header = col()
            .flex_none()
            .px(px(11.))
            .pt(px(7.))
            .pb(px(10.))
            .gap(px(7.))
            .border_b_1()
            .border_color(t.line)
            .child(tools)
            .child(address);
        if pane.search_visible {
            let editing_allowed = editing_allowed && pane.can_search();
            header = header.child(
                row()
                    .h(px(33.))
                    .flex_none()
                    .w_full()
                    .gap(px(7.))
                    .pl(px(10.))
                    .pr(px(1.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(if pane.search.read(cx).focused(w) {
                        t.accent
                    } else {
                        t.edge
                    })
                    .child(icon("search", 15., t.muted))
                    .child(
                        row()
                            .relative()
                            .flex_1()
                            .overflow_hidden()
                            .when(editing_allowed, |e| e.child(pane.search.clone()))
                            .when(!editing_allowed, |e| {
                                e.child(label(caption(pane.search.read(cx).value()), t.secondary))
                            })
                            .child(self.ax.target_as(
                                format!("{}搜索此位置", side(i)),
                                cmd(PaneCmd::FocusSearch),
                                pane.search.read(cx).focused(w),
                                accesskit::Role::TextInput,
                            )),
                    )
                    .child(
                        self.button(cx, cmd(PaneCmd::CloseSearch), "close", "", Kind::Plain)
                            .size(px(28.)),
                    ),
            );
        }
        header
    }
}

pub(super) struct AddressHint(pub(super) SharedString, pub(super) Palette);
impl Render for AddressHint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(510.))
            .shadow_sm()
            .rounded(px(5.))
            .px(px(9.))
            .py(px(4.))
            .bg(self.1.ink)
            .text_color(self.1.bg)
            .font_family("Microsoft YaHei UI")
            .text_size(px(12.))
            .child(self.0.clone())
    }
}
