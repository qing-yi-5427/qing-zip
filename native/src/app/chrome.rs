use super::*;
mod names;

impl Work {
    pub(super) fn show_sidebar(&self) -> bool {
        !self.browsing() || self.prefs.tree
    }
    pub(super) fn body_width(&self) -> f32 {
        self.width
            - if self.show_sidebar() {
                self.sidebar
            } else {
                0.
            }
    }
    pub(super) fn titlebar_height(&self) -> f32 {
        if self.shell { 42. } else { 48. }
    }
    pub(super) fn titlebar(&self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let shell = self.shell;
        let drag = WindowControlArea::Drag;
        let mut bar = row()
            .flex_none()
            .w_full()
            .relative()
            .h(px(self.titlebar_height()))
            .bg(t.rail)
            .border_b_1()
            .border_color(t.line);
        let compact_brand = !shell && (!self.show_sidebar() || self.sidebar < 180.);
        let brand_width = if shell {
            146.
        } else if self.show_sidebar() {
            self.sidebar
        } else {
            164.
        };
        let brand = row()
            .w(px(brand_width))
            .flex_none()
            .pl(px(if compact_brand { 12. } else { 18. }))
            .pr(px(if compact_brand { 6. } else { 10. }))
            .gap(px(if compact_brand { 5. } else { 10. }))
            .h_full()
            .child(
                row()
                    .h_full()
                    .flex_1()
                    .window_control_area(drag)
                    .gap(px(9.))
                    .child(brand(25., cx))
                    .child(
                        label("qing-zip", t.ink)
                            .font_family(BRAND_FONT)
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD),
                    ),
            )
            .when(!shell, |e| {
                e.child(self.plain(cx, Action::Menu(Menu::Main), "menu", ""))
            });
        bar = bar.child(brand);
        if let Some(focus) = &self.tab_strip {
            let mut tabs = row()
                .id("tabs")
                .track_scroll(&self.tabs_scroll)
                .overflow_x_scroll()
                .on_scroll_wheel(cx.listener(|v, e: &ScrollWheelEvent, _, cx| {
                    if e.modifiers.control
                        || v.popup.is_some()
                        || v.form.is_some()
                        || v.panel_return.is_some()
                    {
                        return;
                    }
                    let delta = e.delta.pixel_delta(px(32.));
                    // GPUI already applies horizontal trackpad deltas. Map
                    // a vertical wheel over the strip to horizontal travel.
                    if delta.x != px(0.) || delta.y == px(0.) {
                        return;
                    }
                    let scroll = &v.tabs_scroll;
                    let old = scroll.offset();
                    let x = (old.x + delta.y).clamp(-scroll.max_offset().width, px(0.));
                    if old.x != x {
                        scroll.set_offset(point(x, old.y));
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .min_w_0()
                .gap(px(4.))
                .px(px(4.))
                .h_full();
            // This single roving stop survives removal of its active tab.
            let target = self.active.or_else(|| self.tabs.first().map(|t| t.id));
            let interactive =
                self.form.is_none() && self.popup.is_none() && self.panel_return.is_none();
            // Reserve a drag region, plus button, theme and system buttons.
            let controls = if self.width >= 850. { 272. } else { 228. };
            let tab_room = self.width - brand_width - controls;
            for tab in &self.tabs {
                let id = tab.id;
                let focus = focus.clone();
                let on_key = focus.clone();
                let active = self.browsing() && self.active == Some(id);
                let name = tab.title.label.to_string();
                let shortcut = if active { "  Ctrl+W" } else { "" };
                let close = format!("关闭标签  ·  {name}{shortcut}");
                let (shown, limit) = tab.title.strip(w, tab_room, self.tabs.len());
                let detail = shown.detail;
                let hint = tab.title.location.clone();
                let modified = tab
                    .nested
                    .as_ref()
                    .is_some_and(|(id, _)| self.session_dirty(*id));
                let bg = t.bg.opacity(self.motion.tab(id));
                let color = if active { t.ink } else { t.secondary };
                let tab_button = row()
                    .id(("tab", id))
                    .border_1()
                    .border_color(t.accent.opacity(0.))
                    .when(interactive && target == Some(id), |e| {
                        e.track_focus(&focus)
                            .focus(move |s| s.border_color(t.accent))
                    })
                    .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                        v.tab_key(id, &on_key, e, w, cx)
                    }))
                    .relative()
                    .rounded(px(8.))
                    .bg(bg)
                    .min_w(px(86.))
                    .max_w(limit)
                    .h(px(33.))
                    .pl(px(9.))
                    .pr(px(3.))
                    .gap(px(7.))
                    .cursor_pointer()
                    .flex_none()
                    .when(active && !t.high_contrast, |e| e.shadow_sm())
                    .when(active && t.high_contrast, |e| {
                        e.bg(t.tint).border_color(t.ink)
                    })
                    .when(!active, |e| e.hover(move |s| s.bg(t.hover)))
                    .child(icon(
                        if tab.nested.is_some() {
                            "create"
                        } else {
                            "archive"
                        },
                        16.,
                        if tab.stale { t.gold } else { t.accent },
                    ))
                    .when(modified, |e| {
                        // Overlay the archive glyph without changing tab widths.
                        e.child(
                            div()
                                .absolute()
                                .left(px(20.))
                                .top(px(6.))
                                .size(px(8.))
                                .rounded_full()
                                .bg(t.gold)
                                .border_1()
                                .border_color(bg)
                                .child(self.ax.text(
                                    format!("{} 有尚未写回的修改", name),
                                    accesskit::Role::Status,
                                )),
                        )
                    })
                    .child(label(shown.name, color).flex_none())
                    .when_some(detail, |e, parent| {
                        e.child(label(parent, t.secondary).text_size(px(12.)).flex_none())
                    })
                    .when(
                        interactive && self.tab_hint_dismissed.is_none_or(|(tab, _)| tab != id),
                        move |e| {
                            e.tooltip(move |_, cx| {
                                cx.new(|_| actions::Hint(hint.clone(), t)).into()
                            })
                        },
                    )
                    .map(|button| {
                        let action = Action::Tab(id);
                        let role = accesskit::Role::Tab;
                        if interactive && target == Some(id) {
                            button.child(self.ax.focus_target(
                                name,
                                action,
                                active,
                                role,
                                focus.clone(),
                            ))
                        } else {
                            button.child(self.ax.target_as(name, action, active, role))
                        }
                    })
                    .child(
                        self.named_button(
                            cx,
                            Action::CloseTab(id),
                            "close",
                            "",
                            Kind::Plain,
                            Some(close.into()),
                        )
                        .size(px(23.)),
                    )
                    .on_click(pointer_click(cx, move |v, _, w, cx| {
                        if v.form.is_none() && v.popup.is_none() && v.panel_return.is_none() {
                            v.tab_hint_dismissed = Some((id, w.mouse_position()));
                            v.act(Action::Tab(id), w, cx);
                            w.focus(&focus);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                            v.activate(id, w, cx);
                            v.menu(Menu::Tab, e.position, w, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |v, _, w, cx| v.close_tab(id, w, cx)),
                    );
                tabs = tabs.child(tab_button);
            }
            bar = bar.child(tabs).when(!self.tabs.is_empty(), |e| {
                e.child(self.plain(cx, Action::Open, "plus", ""))
            });
        }
        bar = bar.child(space().h_full().min_w(px(28.)).window_control_area(drag));
        if !shell && self.width >= 850. {
            let (name, scheme) = match self.prefs.theme {
                Scheme::System => ("display", Scheme::Light),
                Scheme::Light => ("sun", Scheme::Dark),
                Scheme::Dark => ("moon", Scheme::System),
            };
            bar = bar
                .child(self.plain(cx, Action::Theme(scheme), name, ""))
                .child(vline(t));
        }
        let button_width = 46.;
        let controls = [
            (0, "min", WindowControlArea::Min),
            (
                1,
                if w.is_maximized() { "restore" } else { "max" },
                WindowControlArea::Max,
            ),
            (2, "close", WindowControlArea::Close),
        ];
        if !shell && self.form.is_some() {
            // The modal blocks tabs, menus and theme changes, but not native
            // caption gestures or the system buttons at the right edge.
            bar = bar.child(
                div()
                    .absolute()
                    .inset_0()
                    .right(px(button_width * controls.len() as f32))
                    .occlude()
                    .window_control_area(drag)
                    .bg(t.rail.opacity(0.42)),
            );
        }
        for (i, symbol, control) in controls {
            bar = bar.child(
                row()
                    .id(("sys", i as usize))
                    .w(px(button_width))
                    .flex_none()
                    .h_full()
                    .justify_center()
                    .window_control_area(control)
                    .group("system")
                    .hover(move |s| {
                        s.bg(if i == 2 {
                            rgb(0xc42b1c).into()
                        } else {
                            t.pressed
                        })
                    })
                    .child(icon(symbol, 15., t.secondary).when(i == 2, |e| {
                        e.group_hover("system", |s| s.text_color(white()))
                    })),
            );
        }
        bar
    }
    pub(super) fn sidebar(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let mut rail = col()
            .flex_none()
            .w(px(self.sidebar))
            .h_full()
            .bg(t.rail)
            .border_r_1()
            .border_color(t.line)
            .px(px(10.))
            .pt(px(16.))
            .pb(px(12.))
            .gap(px(3.));
        for (page, name, symbol) in [
            (Page::Home, "主页", "home"),
            (Page::Recent, "最近打开", "history"),
            (Page::Tools, "工具箱", "tools"),
            (Page::Jobs, "任务", "tasks"),
        ] {
            let count = if page == Page::Jobs {
                self.running()
            } else {
                0
            };
            rail = rail.child(self.nav_button(page, name, symbol, count, cx));
        }
        if self.browsing() {
            rail = rail.child(
                sub("压缩包目录", t)
                    .mt(px(23.))
                    .mb(px(7.))
                    .px(px(11.))
                    .font_weight(FontWeight::MEDIUM),
            );
            let tab = self.tab().unwrap();
            let len = tab.browser().tree_len();
            let scroll = tab.tree_scroll.clone();
            let nodes = uniform_list(
                ("tree", tab.id),
                len,
                cx.processor(|v, range: std::ops::Range<usize>, w, cx| {
                    range
                        .map(|i| v.directory_node(i, w, cx).into_any_element())
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(scroll.clone())
            .min_h_0()
            .flex_1()
            .w_full();
            rail = rail.child(
                self.sidebar_scroll
                    .list("tree-area", nodes, scroll, t, cx)
                    .when(
                        self.form.is_none() && self.popup.is_none() && self.panel_return.is_none(),
                        |e| {
                            e.tab_index(0)
                                .focus(move |s| s.rounded(px(6.)).border_1().border_color(t.accent))
                                .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, _| {
                                    if v.tree_cursor.is_none()
                                        && matches!(
                                            e.keystroke.key.as_str(),
                                            "up" | "down"
                                                | "left"
                                                | "right"
                                                | "home"
                                                | "end"
                                                | "pageup"
                                                | "pagedown"
                                                | "enter"
                                        )
                                        && let Some(tab) = v.tab().filter(|t| !t.pending)
                                    {
                                        v.tree_cursor = tab
                                            .browser()
                                            .tree_position(tab.browser().folder())
                                            .or(Some(0));
                                    }
                                }))
                        },
                    )
                    .flex_1(),
            );
        } else if !self.tabs.is_empty() {
            let mut open = col()
                .id("side-tabs")
                .flex_1()
                .overflow_y_scroll()
                .gap(px(2.));
            for tab in &self.tabs {
                let shown = tab.title.rail(w, self.sidebar);
                let second = shown.detail.is_some();
                let lines = col()
                    .min_w_0()
                    .child(label(shown.name, t.ink).line_height(px(19.)))
                    .when_some(shown.detail, |el, parent| {
                        el.child(sub(parent, t).line_height(px(17.)))
                    });
                open = open.child(
                    self.named_button(
                        cx,
                        Action::Tab(tab.id),
                        "archive",
                        "",
                        Kind::Plain,
                        Some(tab.title.label.clone()),
                    )
                    .when(self.scope_active(0), |e| {
                        let hint = tab.title.location.clone();
                        e.tooltip(move |_, cx| cx.new(|_| actions::Hint(hint.clone(), t)).into())
                    })
                    .w_full()
                    .px(px(9.))
                    .when(second, |e| e.h(px(46.)))
                    .justify_start()
                    .child(lines),
                );
            }
            rail = rail
                .child(sub("已打开", t).mt(px(23.)).mb(px(7.)).px(px(11.)))
                .child(
                    self.sidebar_scroll
                        .wrap("open-tabs-area", open, t, cx)
                        .flex_1(),
                );
        } else {
            rail = rail.child(space());
        }
        rail.child(
            self.plain(cx, Action::Tool("vault"), "lock", "密码本")
                .w_full()
                .justify_start()
                .gap(px(11.))
                .h(px(36.))
                .px(px(12.)),
        )
        .child(self.nav_button(Page::Settings, "设置", "settings", 0, cx))
    }
    fn nav_button(
        &self,
        page: Page,
        name: &'static str,
        symbol: &'static str,
        count: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.t;
        let active = page == self.page;
        let tone = if active { t.accent } else { t.secondary };
        row()
            .id(name)
            .relative()
            .h(px(37.))
            .flex_none()
            .px(px(12.))
            .rounded(px(7.))
            .gap(px(11.))
            .cursor_pointer()
            .bg(t.tint.opacity(self.motion.page(page)))
            .when(active, |e| e.font_weight(FontWeight::SEMIBOLD))
            .when(!active, |e| e.hover(move |s| s.bg(t.hover)))
            .child(icon(symbol, 17., tone))
            .child(label(name, if active { t.accent } else { t.ink }))
            .child(space())
            .when(count > 0, |e| {
                e.child(
                    label(count.to_string(), t.on_fill)
                        .bg(t.fill)
                        .px(px(6.))
                        .text_size(px(11.))
                        .rounded(px(10.)),
                )
            })
            .child(self.ax.target(name.to_string(), Action::Page(page), active))
            .on_click(cx.listener(move |v, _, w, cx| v.act(Action::Page(page), w, cx)))
    }
    fn directory_node(&self, i: usize, w: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.t;
        let el = row()
            .id(("dir", i))
            .relative()
            .h(px(30.))
            .w_full()
            .rounded(px(6.))
            // Reserve the focus stroke so filtering and clicking a folder
            // never shift its label, chevron or accessibility bounds.
            .border_1()
            .border_color(t.accent.opacity(0.))
            .gap(px(5.))
            .pr(px(4.))
            .cursor_pointer();
        let Some(tab) = self.tab() else { return el };
        let b = tab.browser();
        let Some(node) = b.tree_row(i) else { return el };
        let selected = b.folder() == node.path;
        let name = if node.path.is_empty() {
            caption(&tab.name)
        } else {
            caption(node.leaf)
        };
        let Some(target) = tab.tree_target(i) else {
            return el;
        };
        let toggle = row()
            .id(("branch", i))
            .relative()
            .size(px(18.))
            .justify_center()
            .flex_none()
            .rounded(px(4.))
            .when(node.has_children, |e| {
                e.child(icon(
                    if node.expanded { "down" } else { "right" },
                    12.,
                    t.muted,
                ))
                .hover(move |s| s.bg(t.pressed))
                .child(self.ax.target_in(
                    0,
                    format!("{} {name}", if node.expanded { "折叠" } else { "展开" }),
                    Action::TreeToggle(target),
                    false,
                    accesskit::Role::Button,
                ))
                .on_click(cx.listener(move |v, _, w, cx| {
                    cx.stop_propagation();
                    v.act(Action::TreeToggle(target), w, cx);
                }))
            });
        let left = 3. + (node.depth as f32 * 13.).min(self.sidebar - 105.);
        // Reserve the rail padding, chevron, icon, gaps and focus border.
        let width = px(self.sidebar - left - 21. - 18. - 15. - 10. - 5. - 2.);
        let short = names::shorten(&name, node.path.is_empty(), width, w);
        el.pl(px(left - 1.))
            .when(short.is_some() && self.scope_active(0), |el| {
                let hint: SharedString = name.clone().into();
                el.tooltip(move |_, cx| {
                    cx.new(|_| crate::app::actions::Hint(hint.clone(), t))
                        .into()
                })
            })
            .when(selected, |e| e.bg(t.tint))
            .when(!selected, |e| e.hover(move |s| s.bg(t.hover)))
            .when(self.tree_cursor == Some(i), |e| e.border_color(t.accent))
            .child(toggle)
            .child(icon(
                if node.path.is_empty() {
                    "archive"
                } else {
                    "folder"
                },
                15.,
                if selected { t.accent } else { t.muted },
            ))
            .child(
                label(
                    short.unwrap_or_else(|| name.clone()),
                    if selected { t.accent } else { t.secondary },
                )
                .flex_1()
                .text_size(px(12.5)),
            )
            .child(self.ax.tree_item(
                name,
                Action::TreeRow(target),
                node,
                selected,
                self.tree_cursor == Some(i),
            ))
            .on_click(cx.listener(move |v, _, w, cx| {
                v.act(Action::TreeRow(target), w, cx);
            }))
    }
    pub(super) fn status(&self, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let mut bar = row()
            .flex_none()
            .w_full()
            .h(px(34.))
            .gap(px(11.))
            .px(px(16.))
            .bg(t.surface)
            .border_t_1()
            .border_color(t.line)
            .text_size(px(12.));
        if let Some(tab) = self.tab().filter(|_| self.browsing()) {
            let b = tab.browser();
            let scope = if b.query().is_empty() {
                "当前"
            } else {
                "匹配"
            };
            bar = bar.child(sub(format!("{scope} {} 项", b.len()), t).flex_none());
            if self.refreshing_directory(tab) {
                let message = "正在刷新目录…";
                if !tab.numbered() {
                    bar = bar.child(self.ax.text(message.into(), accesskit::Role::Label));
                }
                bar = bar.child(sub(message, t).text_color(t.accent).flex_none());
            } else if tab.pending {
                bar = bar.child(sub("正在更新…", t));
            } else if tab.stale {
                bar = bar.child(label("请刷新目录", t.gold));
            } else if b.query().is_empty() && (self.width >= 860. || self.recent_job().is_none()) {
                bar = bar.child(sub(
                    format!(
                        "整包 {} 个文件  ·  {} 个文件夹",
                        b.file_count(),
                        b.folder_count()
                    ),
                    t,
                ));
            }
        } else if self.closing {
            bar = bar.child(sub("正在安全退出", t));
        } else if self.running() == 0 {
            bar = bar.child(sub("就绪", t));
        }
        bar = bar.child(space());
        if let Some(job) = self.recent_job() {
            let status = if job.running() {
                job.short_status()
            } else {
                job.status.to_owned()
            };
            let n = self.running();
            bar = bar.child(
                self.plain(
                    cx,
                    Action::TaskPanel,
                    "tasks",
                    if n > 1 {
                        format!("{n} 项任务运行中")
                    } else {
                        format!("{}  ·  {status}", job.label)
                    },
                )
                // A pointer visit to recent tasks should not replace the
                // previous focus with this button before its click handler.
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .h(px(26.))
                .max_w(px(340.)),
            );
        }
        if let Some(tab) = self.tab().filter(|tab| self.browsing() && tab.icons) {
            bar = bar.child(self.icon_zoom(tab, cx));
        }
        bar
    }
}
