use super::*;

impl Work {
    pub(super) fn toolbar(&self, tab: &Tab, width: f32, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let b = tab.browser();
        let small = width < 675. || self.prefs.toolbar == "small";
        let large = self.prefs.toolbar == "large" && width > 700.;
        let mut bar = row()
            .flex_none()
            .w_full()
            .h(px(if large {
                66.
            } else if small {
                48.
            } else {
                56.
            }))
            .px(px(15.))
            .gap(px(3.))
            .child(self.plain(cx, Action::Open, "open", if small { "" } else { "打开" }))
            .child(self.plain(
                cx,
                Action::Create,
                "create",
                if small { "" } else { "新建" },
            ))
            .child(vline(t));
        if tab.editable() {
            bar = bar.child(self.plain(cx, Action::Add, "plus", if small { "" } else { "添加" }));
        }
        bar = bar.child(self.plain(cx, Action::Test, "shield", if small { "" } else { "检查" }));
        if width > 810. {
            bar = bar.child(self.plain(cx, Action::Properties, "info", "属性"));
        }
        if tab.nested.is_some() {
            bar = bar.child(self.plain(cx, Action::SaveNested, "save", "保存到外层"));
        }
        let label = if b.selection_len() > 0 {
            "解压选中"
        } else if !tab.data.listing.details.conflicts.is_empty() {
            "编号解压"
        } else if !b.folder().is_empty() {
            "解压目录"
        } else {
            "解压到"
        };
        let trigger = self
            .button(cx, Action::Extract, "extract", label, Kind::Primary)
            .rounded_r_none();
        let more = self
            .button(cx, Action::Menu(Menu::Extract), "down", "", Kind::Primary)
            .rounded_l_none()
            .w(px(30.))
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "down"
                    && !e.keystroke.modifiers.modified()
                    && v.form.is_none()
                    && v.popup.is_none()
                    && v.panel_return.is_none()
                {
                    cx.stop_propagation();
                    w.prevent_default();
                    if !e.is_held {
                        v.act(Action::Menu(Menu::Extract), w, cx);
                    }
                }
            }));
        let mut bar = bar
            .child(space())
            .child(self.plain(cx, Action::Menu(Menu::Archive), "more", ""))
            .child(vline(t));
        if width >= 700. && tab.can_quick_extract() {
            let flavor = actions::Quick::preferred(&self.prefs);
            let selection = b.selection_len() > 0;
            let hint = flavor.hint(selection);
            bar = bar.child(
                self.button(
                    cx,
                    Action::Quick(flavor),
                    "instant",
                    flavor.label(selection),
                    Kind::Subtle,
                )
                .mr(px(5.))
                .tooltip(move |_, cx| cx.new(|_| actions::Hint(hint.into(), t)).into()),
            );
        }
        bar.child(
            row()
                .child(trigger)
                .child(div().w(px(1.)).h(px(32.)).bg(if t.high_contrast {
                    t.on_fill
                } else {
                    t.accent.opacity(0.55)
                }))
                .child(more),
        )
    }
    pub(super) fn pathbar(&self, tab: &Tab, width: f32, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let b = tab.browser();
        let mut bar = row()
            .w_full()
            .flex_none()
            .h(px(47.))
            .px(px(14.))
            .gap(px(3.))
            .border_b_1()
            .border_color(t.line);
        if !self.prefs.tree {
            bar = bar.child(self.plain(cx, Action::Tree, "side", ""));
        }
        for (action, symbol) in [
            (Nav::Back, "left"),
            (Nav::Forward, "right"),
            (Nav::Up, "parent"),
        ] {
            if width < 610. && action == Nav::Forward {
                continue;
            }
            bar = bar.child(
                self.plain(cx, Action::Navigate(action), symbol, "")
                    .size(px(26.)),
            );
        }
        let mut crumbs = row().flex_1().overflow_hidden().ml(px(6.)).gap(px(2.));
        let limit = if width < 780. { 1 } else { 3 };
        let mut folders: Vec<_> = b
            .folder()
            .rmatch_indices('/')
            .take(limit + 1)
            .map(|(end, _)| &b.folder()[..end + 1])
            .collect();
        let collapsed = folders.len() > limit;
        folders.truncate(limit);
        folders.reverse();
        if folders.len() < limit {
            crumbs = crumbs.child(
                self.plain(
                    cx,
                    Action::Navigate(Nav::Folder(String::new())),
                    "",
                    caption(&tab.name),
                )
                .px(px(6.))
                .h(px(27.))
                .max_w(px(if folders.is_empty() { 292. } else { 145. }))
                .flex_shrink()
                .font_weight(FontWeight::SEMIBOLD),
            );
        } else {
            crumbs = crumbs.child(
                self.plain(
                    cx,
                    Action::Navigate(Nav::Folder(String::new())),
                    "archive",
                    "",
                )
                .size(px(25.))
                .flex_none(),
            );
        }
        if collapsed {
            let menu = Menu::Ancestors {
                visible: limit,
                offset: 0,
            };
            crumbs = crumbs.child(
                self.plain(cx, Action::Menu(menu.clone()), "more", "")
                    .size(px(25.))
                    .flex_none()
                    // Covered controls skip the normal focus and anchor registration.
                    // Keep subsequent menu pages attached to this same ellipsis.
                    .when(self.popup.is_some(), |e| {
                        e.child(self.menu_anchors.track(menu))
                    }),
            );
        }
        for path in &folders {
            crumbs = crumbs.child(icon("right", 13., t.muted)).child(
                self.plain(
                    cx,
                    Action::Navigate(Nav::Folder((*path).to_string())),
                    "",
                    caption(leaf(path)),
                )
                .h(px(27.))
                .px(px(5.))
                .flex_shrink(),
            );
        }
        let search = row()
            .relative()
            .w(px(if width < 650. { 148. } else { 216. }))
            .h(px(31.))
            .flex_none()
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .px(px(8.))
            .gap(px(7.))
            .rounded(px(8.))
            .child(icon("search", 15., t.muted))
            .when_some(self.filters.as_ref(), |e, f| {
                e.child(div().flex_1().min_w_0().child(f.files.clone()))
            })
            .child(self.ax.target_as(
                "搜索名称或路径".into(),
                Action::Find,
                self.find_focused,
                accesskit::Role::TextInput,
            ))
            .when(!self.query(cx).is_empty(), |e| {
                e.child(self.plain(cx, Action::Clear, "close", "").size(px(21.)))
            });
        bar = bar.child(crumbs).child(search);
        if !b.query().is_empty() || !b.folder().is_empty() {
            bar = bar.child(
                self.plain(
                    cx,
                    Action::Scope,
                    "",
                    if tab.scope() == Scope::Archive {
                        "全包"
                    } else {
                        if width >= 715. {
                            "目录及子目录"
                        } else {
                            "含子目录"
                        }
                    },
                )
                .text_size(px(12.))
                .px(px(6.)),
            );
        }
        bar.child(self.plain(
            cx,
            Action::Menu(Menu::View),
            if tab.icons { "tools" } else { "list" },
            "",
        ))
    }
}
