use super::*;
use accesskit::Role;

impl Work {
    pub(in crate::app::forms) fn sources_area(
        &self,
        f: &Form,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.t;
        let names = &f.intake.names;
        let count = f.sources.len();
        let id = f.id;
        let rows = uniform_list(
            ("source-rows", id),
            count,
            cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
                v.source_icons(id, range.clone(), cx);
                range
                    .map(|i| v.source_line(i, cx).into_any_element())
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(f.sources_scroll.clone())
        .h(px(count.min(4) as f32 * ROW_HEIGHT))
        .w_full();

        let list = &f.intake.list;
        let selected = list.selected.len();
        let summary = if selected > 0 {
            format!("已选 {selected} / {count} 项")
        } else {
            format!("共 {count} 项")
        };
        let mut header = row()
            .w_full()
            .relative()
            .flex_none()
            .gap(px(if width < 495. { 2. } else { 6. }))
            .child(sub(summary.clone(), t))
            .child(self.ax.text(summary, Role::Label))
            .child(space());
        if selected > 0 {
            header = header
                .child(self.plain(cx, Action::Dialog("unselect-sources"), "", "取消选择"))
                .child(self.plain(cx, Action::Dialog("remove-selected"), "close", "移除所选"));
        } else {
            header = header
                .child(self.plain(cx, Action::Pick(Picker::Files), "plus", "文件"))
                .child(self.plain(cx, Action::Pick(Picker::SourceFolder), "folder", "文件夹"))
                .child(self.plain(cx, Action::Dialog("source-path"), "", "输入路径"));
            if count > 0 {
                header = header
                    .child(self.plain(cx, Action::Dialog("paste"), "paste", ""))
                    .child(self.plain(cx, Action::Dialog("clear-sources"), "", "清空"));
            }
        }
        if list.can_undo() {
            header = header.child(self.plain(cx, Action::Dialog("undo-remove"), "", "撤销移除"));
        }
        let area = col()
            .flex_none()
            .w_full()
            .rounded(px(7.))
            .gap(px(5.))
            .child(header)
            .when(names.count > 0 || names.custom > 0, |area| {
                area.child(self.names_status(f, cx))
            })
            .when(matches!(f.kind, FormType::Maintenance("add")), |e| {
                e.children(f.add_advice().into_iter().map(|message| {
                    div()
                        .relative()
                        .w_full()
                        .text_color(t.gold)
                        .child(self.ax.text(message.clone(), Role::Status))
                        .child(message)
                }))
            })
            .when(count > 0, |e| {
                e.child(
                    f.list_scroll
                        .list(
                            ("source-scroll", f.id),
                            rows,
                            f.sources_scroll.clone(),
                            t,
                            cx,
                        )
                        .flex_none(),
                )
            })
            .when(count == 0, |e| {
                let prompt = match f.kind {
                    FormType::Maintenance("add") => "将要添加的文件和文件夹拖到这里",
                    FormType::Tool("hash") => "将要校验的文件和文件夹拖到这里",
                    _ => "将要压缩的文件和文件夹拖到这里",
                };
                e.child(
                    row()
                        .relative()
                        .w_full()
                        .h(px(62.))
                        .rounded(px(7.))
                        .bg(t.surface)
                        .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(t.tint))
                        .justify_center()
                        .child(self.ax.text(prompt.to_owned(), Role::Label))
                        .gap(px(9.))
                        .child(sub(prompt, t))
                        .child(self.plain(cx, Action::Dialog("paste"), "paste", "粘贴文件")),
                )
            });
        DropZone::Sources(id)
            .bind(area, t.tint, cx)
            .into_any_element()
    }

    fn names_status(&self, f: &Form, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let names = &f.intake.names;
        let warning = names.count > 0 || !f.can_alias();
        let text = if !f.can_alias() {
            "当前格式不支持自定义包内名称".to_owned()
        } else if warning {
            format!("{} 个来源的包内路径冲突", names.count)
        } else {
            format!("已调整 {} 个包内名称", names.custom)
        };
        row()
            .w_full()
            .flex_none()
            .relative()
            .gap(px(4.))
            .child(self.ax.text(text.clone(), Role::Status))
            .child(
                label(text, if warning { t.gold } else { t.secondary })
                    .text_size(px(12.))
                    .flex_1(),
            )
            .when(names.count > 0 && f.can_alias(), |e| {
                e.child(self.plain(cx, Action::Dialog("keep-parent"), "", "保留上一级"))
            })
            .when(names.custom > 0, |e| {
                e.child(self.plain(cx, Action::Dialog("reset-names"), "", "还原名称"))
            })
            .when(warning, |e| {
                e.child(self.plain(cx, Action::Toggle("separate"), "", "分别压缩"))
            })
    }

    fn source_line(&self, i: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.t;
        let mut line = row()
            .id(("source-line", i))
            .h(px(ROW_HEIGHT))
            .w_full()
            .rounded(px(5.))
            .px(px(5.))
            .gap(px(8.));
        let Some(f) = self.form.as_ref() else {
            return line;
        };
        let Some(path) = f.sources.get(i) else {
            return line;
        };
        let id = f.id;
        let list = &f.intake.list;
        let selected = list.selected.contains(&i);
        let alias = f
            .aliases
            .get(i)
            .filter(|n| !n.is_empty() && !f.checked("separate"))
            .map_or_else(|| leaf(path), String::as_str);
        let directory = f.source_icons.directory(path);
        let item = format!(
            "{}  {}",
            if directory { "文件夹" } else { "文件" },
            caption(alias)
        );
        let conflict = f.intake.names.conflict(i);
        let details = f.intake.locations.display(i, path, alias);
        let hint = SharedString::from(caption(path));
        let archive = !directory
            && matches!(f.kind, FormType::Create)
            && path.rsplit_once('.').is_some_and(|(_, ext)| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "zip"
                        | "zipx"
                        | "rar"
                        | "7z"
                        | "001"
                        | "tar"
                        | "tzst"
                        | "tgz"
                        | "gz"
                        | "bz2"
                        | "xz"
                        | "zst"
                        | "cab"
                        | "iso"
                        | "wim"
                )
            });

        line = line
            .relative()
            .cursor_pointer()
            .when(selected, |e| e.bg(t.tint))
            .when(!selected, |e| e.hover(move |s| s.bg(t.surface)))
            .when(!selected && list.cursor == Some(i), |e| e.bg(t.surface))
            .child(self.ax.target_in(
                id,
                item,
                Action::SelectSource(id, i),
                selected,
                Role::ListBoxOption,
            ))
            .when(f.sources.len() > 1, |e| {
                e.child(
                    row()
                        .id(("mark-source", i))
                        .relative()
                        .flex_none()
                        .justify_center()
                        .w(px(21.))
                        .h_full()
                        .child(checkbox(t, selected))
                        .child(self.ax.target_in(
                            id,
                            format!("选择 {}", caption(alias)),
                            Action::ToggleSource(id, i),
                            selected,
                            Role::CheckBox,
                        ))
                        .on_click(cx.listener(move |v, event: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            let mut modifiers = event.modifiers();
                            modifiers.control = true;
                            v.select_source(id, i, modifiers, w, cx);
                        })),
                )
            })
            .child(file_icon(path, directory, 17., t, cx))
            .child(
                label(caption(alias), if selected { t.accent } else { t.ink })
                    .max_w(relative(0.51)),
            )
            .child(
                label(caption(&details), t.muted)
                    .text_size(px(12.))
                    .flex_1(),
            )
            .when(self.scope_active(id), |line| {
                line.tooltip(move |_, cx| {
                    cx.new(|_| crate::app::actions::Hint(hint.clone(), t))
                        .into()
                })
            })
            .when(conflict, |e| {
                let name = "重名".to_string();
                e.child(
                    label(name.clone(), t.gold)
                        .text_size(px(12.))
                        .relative()
                        .child(self.ax.text_in(id, name, Role::Status)),
                )
            })
            .when(!conflict && archive, |e| {
                e.child(sub("原样放入", t).relative().child(self.ax.text_in(
                    id,
                    "原样放入".to_owned(),
                    Role::Label,
                )))
            })
            .on_click(cx.listener(move |v, event: &ClickEvent, w, cx| {
                cx.stop_propagation();
                v.select_source(id, i, event.modifiers(), w, cx);
            }));
        if f.can_alias() {
            line = line.child(self.plain(cx, Action::Alias(i), "edit", "").size(px(25.)));
        }
        line.child(self.plain(cx, Action::Remove(i), "close", "").size(px(25.)))
    }
}
