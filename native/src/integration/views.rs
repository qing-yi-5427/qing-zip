use super::*;

impl Integration {
    pub(super) fn shell(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t;
        let compact = w.viewport_size().height < px(524.);
        let mut rows =
            col()
                .w_full()
                .flex_none()
                .px(px(22.))
                .py(px(if compact { 5. } else { 11. }));
        for (i, menu) in MENUS.into_iter().enumerate() {
            let state = self.menu(menu);
            let current = state.and_then(|s| s.as_ref().ok());
            let (symbol, help) = match menu {
                Menu::Quick => (
                    "extract",
                    if current.is_some_and(|s| s.paired == Some(false)) {
                        "逐层解压到原包旁的独立目录，全部成功后回收原包。"
                    } else {
                        "逐层解压到原包旁的独立目录。"
                    },
                ),
                Menu::KeepInitial => (
                    "shield",
                    match current {
                        Some(s) if s.enabled => "一键解压成功后仍保留初始压缩包。",
                        Some(_) => "全部成功后直接回收原包。取消、跳过或无法确认时保留。",
                        None => "管理一键解压完成后的原包保留方式。",
                    },
                ),
                Menu::Folder => ("folder", "在文件夹的右键菜单中显示“用 qing-zip 压缩”。"),
                Menu::File => (
                    "file",
                    "多选后可以一起压缩。混选文件和文件夹时请同时启用两项。",
                ),
                Menu::Open => ("open", "为文件添加单独的打开入口，保留 Windows 默认应用。"),
            };
            if i > 0 {
                rows = rows.child(divider(t));
            }
            let name = menu_title(menu);
            let mut line = row()
                .h(px(if compact { 64. } else { 75. }))
                .w_full()
                .gap(px(15.))
                .px(px(6.))
                .child(icon(symbol, 20., t.secondary));
            let mut text = col()
                .flex_auto()
                .gap(px(4.))
                .child(fixed_text(name, t.ink).font_weight(FontWeight::MEDIUM));
            if let Some(Err(error)) = state {
                text = text.child(fixed_text(caption(error), t.gold).text_size(px(12.)));
            } else {
                text = text.child(sub(help, t));
            }
            line = line.child(text).child(space());
            if let Some(state) = current {
                let enabled = state.enabled;
                let action = Action::Menu(menu);
                let mut track = row()
                    .relative()
                    .id(("menu-switch", i))
                    .w(px(38.))
                    .h(px(22.))
                    .border_1()
                    .border_color(t.accent.opacity(0.))
                    .p(px(2.))
                    .rounded_full()
                    .flex_none()
                    .bg(if enabled { t.fill } else { t.muted })
                    .when(enabled, |s| s.justify_end())
                    .child(div().rounded_full().size(px(16.)).bg(if enabled {
                        t.on_fill
                    } else if t.high_contrast {
                        t.bg
                    } else {
                        white()
                    }));
                if self.busy.is_none() {
                    track = track
                        .focus(move |s| s.border_color(t.ink))
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.85))
                        .map(|button| {
                            self.ax.control(
                                button,
                                format!("{name}。{help}"),
                                action,
                                enabled,
                                accesskit::Role::CheckBox,
                                cx,
                            )
                        })
                        .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                                w.prevent_default();
                                cx.stop_propagation();
                                if !e.is_held && !e.keystroke.modifiers.modified() {
                                    v.act(action, w, cx);
                                }
                            }
                        }))
                        .on_click(pointer_click(cx, move |v, _, w, cx| v.act(action, w, cx)));
                }
                line = line.child(track);
            } else {
                line = line.child(
                    sub(
                        if self.isolated {
                            "未连接"
                        } else if self.busy.is_some() {
                            "读取中"
                        } else {
                            "不可用"
                        },
                        t,
                    )
                    .flex_none(),
                );
            }
            rows = rows.child(line);
        }
        self.menu_scroll
            .wrap(
                "menus-viewport",
                div()
                    .id("integration-menus")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(rows),
                t,
                cx,
            )
            .flex_1()
            .into_any_element()
    }

    fn format(&self, position: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t;
        let Some(&index) = self.catalog.filtered.get(position) else {
            return div().into_any_element();
        };
        let Some(format) = self.catalog.rows.get(index) else {
            return div().into_any_element();
        };
        let action = Action::Format(index);
        let current = self.cursor == position;
        let state = match format.registered() {
            Some(true) => "已注册",
            Some(false) => "未注册",
            None => "未读取",
        };
        let mut line = row()
            .id(("format", index))
            .w_full()
            .relative()
            .h(px(39.))
            .px(px(25.))
            .when(current, |s| s.bg(t.tint))
            .when(!current, |s| s.hover(move |h| h.bg(t.surface)));
        let enabled = format.status.is_some() && self.busy.is_none() && !self.isolated;
        let mut name = row().w(px(193.)).gap(px(10.)).flex_none();
        if enabled {
            name = name.child(checkbox(t, format.selected));
        }
        name = name
            .child(
                fixed_text(format.code.to_ascii_uppercase(), t.ink).font_weight(FontWeight::MEDIUM),
            )
            .when(format.common, |s| s.child(sub("常用", t)));
        line = line
            .child(name)
            .child(
                fixed_text(
                    if format.changed() {
                        if format.selected {
                            "待新增"
                        } else {
                            "待移除"
                        }
                    } else {
                        state
                    },
                    if format.changed() {
                        t.accent
                    } else {
                        t.secondary
                    },
                )
                .w(px(132.))
                .flex_none(),
            )
            .child(
                fixed_text(format.default_app(), t.secondary)
                    .w(px(104.))
                    .flex_none(),
            );
        if let Some(progid) = format
            .status
            .as_ref()
            .and_then(|s| s.current_progid.as_deref())
        {
            line = line.child(
                label(caption(progid), t.muted)
                    .text_size(px(12.))
                    .flex_auto(),
            );
        }
        if self.busy.is_none() {
            let description = format!(
                "{}，{}，默认应用{}",
                format.code,
                state,
                format.default_app()
            );
            if enabled {
                line = line
                    .cursor_pointer()
                    .child(self.ax.target_as(
                        description,
                        action,
                        format.selected,
                        accesskit::Role::CheckBox,
                    ))
                    .on_click(cx.listener(move |v, _, w, cx| v.act(action, w, cx)));
            } else {
                line = line.child(self.ax.target_as(
                    description,
                    action,
                    current,
                    accesskit::Role::ListBoxOption,
                ));
            }
        }
        line.into_any_element()
    }

    pub(super) fn formats(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t;
        let focused = self.search.read(cx).focused(w);
        let mut search = row()
            .relative()
            .w(px(185.))
            .h(px(32.))
            .gap(px(6.))
            .px(px(9.))
            .rounded(px(7.))
            .border_1()
            .border_color(if focused { t.accent } else { t.edge })
            .child(icon("search", 15., t.muted))
            .child(div().min_w_0().flex_1().child(self.search.clone()))
            .child(self.ax.target_as(
                "搜索格式".into(),
                Action::Search,
                focused,
                accesskit::Role::TextInput,
            ));
        if !self.search.read(cx).value().is_empty() {
            search = search.child(
                self.button(cx, Action::Clear, "close", "", Kind::Plain)
                    .size(px(23.)),
            );
        }
        let mut tools = row()
            .h(px(57.))
            .flex_none()
            .w_full()
            .px(px(22.))
            .gap(px(6.))
            .child(search)
            .child(sub(format!("{} 种格式", self.catalog.filtered.len()), t))
            .child(space());
        if self.catalog.loaded() && !self.isolated {
            tools = tools.child(self.button(cx, Action::Common, "", "勾选常用格式", Kind::Plain));
            if self.catalog.dirty() > 0 {
                tools =
                    tools.child(self.button(cx, Action::Refresh, "refresh", "刷新", Kind::Plain));
            } else if self.catalog.count() > 0 {
                tools = tools.child(self.button(
                    cx,
                    Action::Repair,
                    "repair",
                    "修复打开方式",
                    Kind::Plain,
                ));
            }
        }
        let headings = row()
            .w_full()
            .h(px(32.))
            .px(px(25.))
            .flex_none()
            .bg(t.surface)
            .child(sub("文件类型", t).w(px(193.)))
            .child(sub("打开方式", t).w(px(132.)))
            .child(sub("当前默认应用", t));
        let mut body = col()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(tools)
            .child(headings)
            .child(divider(t));
        let n = self.catalog.filtered.len();
        if n == 0 {
            return body
                .child(
                    col()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(fixed_text("没有匹配的格式", t.secondary))
                        .child(self.button(cx, Action::Reset, "", "清除搜索", Kind::Plain)),
                )
                .into_any_element();
        }
        let list = uniform_list(
            ("integration-formats", self.generation),
            n,
            cx.processor(|v, range: std::ops::Range<usize>, _, cx| {
                range.map(|i| v.format(i, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.list.clone())
        .flex_1()
        .min_h_0()
        .w_full();
        body = body.child(
            self.formats_scroll
                .list("format-viewport", list, self.list.clone(), t, cx)
                .flex_1(),
        );
        body.into_any_element()
    }

    pub(super) fn editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t;
        let built_in = self.editor.is_empty();
        let path = if built_in {
            "Windows 记事本".to_owned()
        } else {
            caption(&self.editor)
        };
        let title = if built_in {
            "记事本".to_owned()
        } else {
            caption(leaf(&self.editor))
        };
        let mut buttons = row().gap(px(8.));
        if self.settings.is_some() {
            buttons =
                buttons.child(self.button(cx, Action::Pick, "open", "选择编辑器…", Kind::Subtle));
            if !built_in {
                buttons =
                    buttons.child(self.button(cx, Action::Notepad, "", "使用记事本", Kind::Plain));
            }
        }
        let panel=div().id("editor-panel").flex_1().min_h_0().w_full().child(
            col().px(px(28.)).py(px(32.)).gap(px(21.)).w_full()
                .child(fixed_text("编辑归档中的文件",t.ink).text_size(px(17.)).font_weight(FontWeight::SEMIBOLD))
                .child(row().gap(px(15.)).child(icon("edit",28.,t.accent))
                    .child(col().gap(px(4.)).flex_auto()
                        .child(fixed_text(title,t.ink).font_weight(FontWeight::MEDIUM))
                        .child(div().id("editor-selection").max_h(px(80.)).overflow_y_scroll().line_height(px(19.))
                            .text_size(px(12.)).text_color(t.secondary).child(path))))
                .child(buttons)
                .child(divider(t))
                .child(div().line_height(px(22.)).text_color(t.secondary)
                    .child("选择受信任的 Windows 应用程序。编辑完成后退出编辑器，再返回 qing-zip 核对修改并决定是否写回原包。"))
        );
        self.editor_scroll
            .wrap("editor-viewport", panel, t, cx)
            .flex_1()
            .into_any_element()
    }
}
