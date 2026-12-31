use super::*;

pub(super) const ROW_HEIGHT: f32 = 34.;
const NUMBER_WIDTH: f32 = 148.;

fn number(text: impl Into<SharedString>, t: Palette) -> Div {
    sub(text, t).w(px(NUMBER_WIDTH)).flex_none().text_right()
}

impl Files {
    pub(in crate::files) fn stream_sheet(
        &self,
        form: &Form,
        list: &StreamList,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.t;
        let plan = &list.plan;
        let count = plan.count();
        let selected = plan.selected.len();
        let cmd = |cmd| Action::Form(FormCmd::Stream(cmd));
        let mut tools = row().gap(px(8.));
        if list.current && count > 0 {
            let all = plan.all_selected();
            let selection = format!("已选 {selected} / {count} 项");
            tools = tools
                .child(self.button(
                    cx,
                    cmd(StreamCmd::SelectAll(!all)),
                    "",
                    if all { "取消全选" } else { "全选" },
                    Kind::Plain,
                ))
                .child(
                    sub(selection.clone(), t)
                        .relative()
                        .child(self.ax.text(selection, accesskit::Role::Status)),
                )
                .child(sub("空格选择    F2 改名", t));
        }
        tools = tools.child(space());
        if !self.busy() {
            tools = tools.child(self.button(
                cx,
                cmd(StreamCmd::Refresh),
                "refresh",
                "重新读取",
                Kind::Plain,
            ));
        }
        let mut page = col()
            .gap(px(9.))
            .child(self.description(&plan.inventory.path))
            .child(tools);
        if !list.current {
            let status = if self.running.is_some() {
                "正在核对清单…"
            } else {
                "清单未确认，原有选择和文件名仍保留。重新读取后可继续导出。"
            };
            return page.child(self.description(status));
        }
        if count == 0 {
            return page.child(self.description("此项目没有附加数据流。"));
        }
        let scope = self.ax.current_scope();
        page = page
            .child(
                row()
                    .relative()
                    .px(px(10.))
                    .gap(px(10.))
                    .pl(px(35.))
                    .child(sub("数据流名称", t).flex_1())
                    .child(number("大小（字节）", t))
                    .child(number("已分配（字节）", t))
                    .child(sub("导出文件名", t).flex_1())
                    .child(div().w(px(26.)))
                    .child(self.ax.text(
                        "数据流名称，大小（字节），已分配（字节），导出文件名".into(),
                        accesskit::Role::Label,
                    )),
            )
            .child(
                col()
                    .id("stream-shell")
                    .track_focus(&list.focus)
                    .relative()
                    .h(px((self.height * 0.27).min(250.)))
                    .flex_none()
                    .w_full()
                    .child(
                        uniform_list(
                            "streams",
                            count,
                            cx.processor(move |v, range: std::ops::Range<usize>, w, cx| {
                                range
                                    .map(|n| v.stream_row(scope, n, w, cx).into_any_element())
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(list.scroll.clone())
                        .size_full(),
                    )
                    .child(scrollbar(&list.drag, list.scroll.clone(), t, cx)),
            );
        if let Some(n) = list.editing {
            page = page
                .child(
                    row()
                        .gap(px(10.))
                        .child(self.form_field(form, 1, "输出文件名").flex_auto())
                        .child(self.button(cx, cmd(StreamCmd::Done), "check", "应用", Kind::Plain))
                        .child(self.button(
                            cx,
                            cmd(StreamCmd::CancelEdit),
                            "",
                            "放弃修改",
                            Kind::Plain,
                        )),
                )
                .child(self.description(&format!(
                    "正在修改 {} 的导出文件名",
                    plan.inventory.streams[n].name
                )));
        }
        page.child(self.picker_field(form, 0, "导出文件夹", cx))
            .child(
                self.note(
                    "导出为普通新文件。保留来源和已有同名文件，取消或失败时保留已完成的输出。",
                ),
            )
    }

    fn stream_row(
        &self,
        scope: u64,
        n: usize,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.t;
        let row = row()
            .id(("stream", n))
            .w_full()
            .h(px(ROW_HEIGHT))
            .relative()
            .rounded(px(5.))
            .px(px(9.))
            .gap(px(10.));
        if scope != self.ax.current_scope() {
            return row;
        }
        let Some(Form {
            sheet: Sheet::Streams(list),
            ..
        }) = &self.form
        else {
            return row;
        };
        let plan = &list.plan;
        let Some(entry) = plan.inventory.streams.get(n) else {
            return row;
        };
        let selected = plan.selected.contains(&n);
        let focused = list.cursor == n && list.focus.is_focused(w);
        let title = caption(&entry.name);
        let name = caption(plan.output_name(n));
        let action = Action::Form(FormCmd::Stream(StreamCmd::Toggle(n)));
        let details = format!(
            "{title}，大小 {} 字节，已分配 {} 字节，导出为 {name}",
            entry.size, entry.allocated_size
        );
        let hint = SharedString::from(format!("{title}  →  {name}"));
        let generation = self.form_generation;
        row.border_1()
            .border_color(if focused {
                t.accent
            } else {
                t.accent.opacity(0.)
            })
            .when(selected, |r| r.bg(t.tint))
            .hover(move |s| s.bg(t.hover))
            .cursor_pointer()
            .tooltip(move |_, cx| cx.new(|_| header::AddressHint(hint.clone(), t)).into())
            .child(checkbox(t, selected))
            .child(label(title, t.ink).flex_1())
            .child(number(entry.size.to_string(), t))
            .child(number(entry.allocated_size.to_string(), t))
            .child(label(name, t.secondary).flex_1())
            .child(self.ax.list_item_in(
                scope,
                details,
                (!self.busy()).then_some(action),
                selected,
                focused,
            ))
            .child(
                self.button(
                    cx,
                    Action::Form(FormCmd::Stream(StreamCmd::Edit(n))),
                    "edit",
                    "",
                    Kind::Plain,
                )
                .size(px(26.)),
            )
            .on_click(cx.listener(move |v, _, w, cx| {
                if v.form_generation == generation {
                    v.act(action, w, cx);
                }
            }))
    }
}
