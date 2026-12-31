use super::*;
use render::side;

pub(super) const FILE_HEIGHT: f32 = 32.;
pub(super) const TREE_HEIGHT: f32 = 30.;

impl Files {
    pub(super) fn pane(&self, i: usize, w: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.t;
        let pane = &self.panes[i];
        let place = pane.location.as_ref();
        let cmd = |cmd| Action::Pane(i, cmd);
        let interactive =
            self.form.is_none() && self.menu.is_none() && !self.busy() && pane.ready().is_ok();
        let keyboard = interactive && i == self.active && self.focus.is_focused(w);
        let mut panel = col()
            .id(("pane", i))
            .flex_1()
            .h_full()
            .overflow_hidden()
            .child(self.pane_header(i, w, cx));
        if let Some(error) = &pane.error {
            let message = caption(error);
            panel = panel.child(
                row()
                    .px(px(12.))
                    .flex_none()
                    .gap(px(8.))
                    .h(px(36.))
                    .child(
                        label(message.clone(), t.red).flex_1().relative().child(
                            self.ax
                                .text(format!("{} {message}", side(i)), accesskit::Role::Alert),
                        ),
                    )
                    .child(self.button(cx, cmd(PaneCmd::Error), "", "详情", Kind::Plain)),
            );
        }
        if !pane.pending && (pane.stale || pane.probe_failed && pane.error.is_none()) {
            let warning = if pane.stale {
                "压缩包已更改，请刷新后继续。"
            } else {
                "自动刷新已暂停，请手动刷新。"
            };
            panel = panel.child(
                row()
                    .id(("attention", i))
                    .px(px(12.))
                    .flex_none()
                    .gap(px(8.))
                    .h(px(36.))
                    .child(
                        label(warning, t.gold).flex_1().relative().child(
                            self.ax
                                .text(format!("{} {warning}", side(i)), accesskit::Role::Status),
                        ),
                    )
                    .child(self.button(cx, cmd(PaneCmd::Refresh), "refresh", "刷新", Kind::Plain)),
            );
        }
        let mut content = div()
            .flex()
            .flex_row()
            .min_w_0()
            .flex_1()
            .w_full()
            .min_h_0();
        if pane.tree_visible
            && let Some(place) = place
        {
            let width = (self.width * 0.144).clamp(112., 205.);
            let tree = col()
                .id(("tree-shell", i))
                .relative()
                .w(px(width))
                .h_full()
                .flex_none()
                .bg(t.surface)
                .border_r_1()
                .border_color(t.line)
                .pt(px(3.))
                .px(px(4.))
                .child(
                    uniform_list(
                        ("tree", i),
                        place.tree_len(),
                        cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|n| v.tree_row(i, n, keyboard, cx).into_any_element())
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(pane.tree.clone())
                    .min_h_0()
                    .flex_1()
                    .w_full(),
                )
                .child(scrollbar(&pane.tree_drag, pane.tree.clone(), t, cx));
            content = content.child(tree);
        }
        let count = place.map_or(0, Place::count);
        let mut list = col()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .child(self.table_header(i, cx));
        if count > 0 {
            list = list.child(
                col()
                    .id(("list-shell", i))
                    .relative()
                    .min_h_0()
                    .flex_1()
                    .w_full()
                    .child(
                        uniform_list(
                            ("file-list", i),
                            count,
                            cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
                                range
                                    .map(|n| {
                                        v.file_row(i, n, interactive, keyboard, cx)
                                            .into_any_element()
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(pane.list.clone())
                        .min_h_0()
                        .flex_1()
                        .w_full()
                        .when(pane.pending && !pane.search_visible, |l| l.opacity(0.55)),
                    )
                    .child(scrollbar(&pane.list_drag, pane.list.clone(), t, cx)),
            );
        } else {
            let text = if pane.pending {
                "正在读取…"
            } else if pane.error.is_some() {
                "此位置不可用"
            } else if place.is_some_and(|p| !p.query().is_empty()) {
                "没有匹配的项目"
            } else {
                "此位置为空"
            };
            list = list.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap(px(12.))
                    .child(icon(
                        if pane.search_visible {
                            "search"
                        } else {
                            "folder"
                        },
                        30.,
                        t.edge,
                    ))
                    .child(div().text_size(px(12.)).text_color(t.muted).child(text)),
            );
        }
        let list = if interactive {
            self.drop_list(list, i, cx)
        } else {
            list
        };
        panel
            .child(content.child(list))
            .child(self.pane_status(i, cx))
            .on_click(cx.listener(move |v, _, w, cx| {
                if v.form.is_none()
                    && v.menu.is_none()
                    && !v.busy()
                    && !v.panes[i].path.read(cx).focused(w)
                    && !v.panes[i].search.read(cx).focused(w)
                {
                    v.focus_pane(i, w, cx);
                }
            }))
    }

    fn table_header(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let place = self.panes[i].location.as_ref();
        let selected = place.is_some_and(|p| p.selected_count() > 0);
        let partial = selected && place.is_some_and(|p| p.selected_count() < p.count());
        let all = Action::Pane(i, PaneCmd::All);
        let mut header = row()
            .h(px(31.))
            .flex_none()
            .w_full()
            .px(px(12.))
            .gap(px(10.))
            .child(
                row()
                    .id(("all", i))
                    .relative()
                    .flex_none()
                    .cursor_pointer()
                    .child(if partial {
                        checkbox(t, false)
                            .border_color(t.fill)
                            .bg(t.fill)
                            .child(div().w(px(9.)).h(px(2.)).rounded(px(1.)).bg(t.on_fill))
                    } else {
                        checkbox(t, selected)
                    })
                    .child(self.ax.target_as(
                        format!(
                            "{}{}",
                            side(i),
                            if partial {
                                "取消部分选择"
                            } else if selected {
                                "取消选择"
                            } else {
                                "全选"
                            }
                        ),
                        all,
                        selected && !partial,
                        accesskit::Role::CheckBox,
                    ))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        cx.stop_propagation();
                        v.act(all, w, cx);
                    })),
            );
        for (n, col, text) in [(0, Column::Name, "名称"), (1, Column::Size, "大小")] {
            let active = place.is_some_and(|p| p.column() == col);
            let descending = place.is_some_and(Place::descending);
            let action = Action::Pane(i, PaneCmd::Sort(col));
            header = header.child(
                row()
                    .id(("column", n as usize))
                    .relative()
                    .gap(px(5.))
                    .cursor_pointer()
                    .h_full()
                    .when(n == 0, |r| r.flex_1())
                    .when(n == 1, |r| r.w(px(82.)).flex_none().justify_end())
                    .child(sub(text, t))
                    .when(active, |r| {
                        r.child(icon(if descending { "down" } else { "up" }, 12., t.muted))
                    })
                    .child(
                        self.ax
                            .target(format!("{}按{text}排序", side(i)), action, false),
                    )
                    .on_click(cx.listener(move |v, _, w, cx| {
                        cx.stop_propagation();
                        v.act(action, w, cx);
                    })),
            );
        }
        header
    }

    fn pane_status(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let pane = &self.panes[i];
        let place = pane.location.as_ref();
        let local = place.and_then(Place::local);
        let shown = place.map_or(0, Place::count);
        let more = pane.more_command(None);
        let status = if pane.pending {
            "正在读取…".to_owned()
        } else if let Some(b) = local.filter(|b| b.has_more()) {
            if !b.query().is_empty() {
                format!("匹配 {shown} 项，已加载 {} / {}", b.loaded(), b.total())
            } else {
                format!("已加载 {} / {} 项", b.loaded(), b.total())
            }
        } else {
            format!("{shown} 项")
        };
        let selected = pane.selected_count();
        let announcement = format!("{}，{status}，已选 {selected} 项", side(i));
        row()
            .border_t_1()
            .border_color(t.line)
            .px(px(13.))
            .flex_none()
            .h(px(39.))
            .gap(px(10.))
            .child(
                sub(status, t)
                    .relative()
                    .child(self.ax.text(announcement, accesskit::Role::Status)),
            )
            .when(selected > 0, |e| {
                e.child(
                    sub(format!("已选 {selected} 项"), t).text_color(if i == self.active {
                        t.accent
                    } else {
                        t.secondary
                    }),
                )
            })
            .child(space())
            .when_some(more, |e, page| {
                e.child(self.button(cx, Action::Pane(i, page), "down", "继续加载", Kind::Plain))
            })
    }

    /// UIA focus is independent of activation, selection and its range anchor.
    pub(super) fn focus_row(&mut self, i: usize, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.form.is_some() || self.menu.is_some() {
            return;
        }
        if let Some(pane) = self.panes.get_mut(i).filter(|p| p.ready().is_ok())
            && let Some(place) = &mut pane.location
            && both!(place,b=>b.focus(n))
        {
            reveal_row(&pane.list, n, FILE_HEIGHT);
            self.focus_pane(i, w, cx);
        }
    }

    fn file_row(
        &self,
        i: usize,
        n: usize,
        interactive: bool,
        keyboard: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.t;
        let pane = &self.panes[i];
        let mut cell = row()
            .id(("file-row", n))
            .relative()
            .w_full()
            .h(px(FILE_HEIGHT))
            .pl(px(12.))
            .pr(px(12.))
            .gap(px(10.));
        let Some(place) = &pane.location else {
            return cell;
        };
        let Some(item) = place.item(n) else {
            return cell;
        };
        let selected = place.selected(n);
        let cursor = i == self.active && place.cursor() == Some(n) && pane.tree_cursor.is_none();
        let color = if item.linked { t.muted } else { t.ink };
        let name = caption(item.name);
        let parent = place.match_parent(&item).map(caption);
        let action = Action::Pane(i, PaneCmd::Toggle(n));
        cell = cell
            .when(selected, |e| {
                e.bg(if i == self.active {
                    t.selection
                } else {
                    t.hover
                })
            })
            .when(cursor, |e| {
                e.child(
                    div()
                        .absolute()
                        .top(px(5.))
                        .bottom(px(5.))
                        .left(px(3.))
                        .w(px(2.))
                        .bg(t.accent),
                )
            })
            .when(!selected, |e| e.hover(move |s| s.bg(t.hover)))
            .when(!item.linked, |e| {
                e.cursor_pointer().child(
                    row()
                        .id("select")
                        .relative()
                        .flex_none()
                        .child(checkbox(t, selected))
                        .on_click(cx.listener(move |v, ev: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            if ev.click_count() == 1 {
                                v.row_click(
                                    i,
                                    n,
                                    Modifiers {
                                        control: true,
                                        ..ev.modifiers()
                                    },
                                    false,
                                    w,
                                    cx,
                                );
                            }
                        })),
                )
            })
            .when(item.linked, |e| e.child(icon("pop", 15., t.muted)))
            .child(file_icon(item.name, item.directory, 17., t, cx))
            .child(label(name.clone(), color).flex_1())
            .when_some(parent.clone(), |cell, parent| {
                cell.child(sub(parent, t).max_w(relative(0.35)))
            })
            .when(item.encrypted, |e| e.child(icon("lock", 13., t.muted)));
        if item.linked {
            cell = cell.child(
                self.button(
                    cx,
                    Action::Pane(i, PaneCmd::Inspect(n)),
                    "edit",
                    "查看链接",
                    Kind::Plain,
                )
                .h(px(28.)),
            );
        } else {
            let size = if item.directory {
                "".into()
            } else {
                item.size.map(bytes).unwrap_or_else(|| "未知".into())
            };
            cell = cell.child(sub(size.clone(), t).flex_none());
            if self.form.is_none() && self.menu.is_none() {
                let details = if let Some(parent) = parent {
                    let text = SharedString::from(caption(item.path));
                    cell = cell.tooltip(move |_, cx| {
                        cx.new(|_| header::AddressHint(text.clone(), t)).into()
                    });
                    format!("{} {name}，位于 {parent}，{size}", side(i))
                } else {
                    format!("{} {name} {size}", side(i))
                };
                cell = cell.child(self.ax.list_item(
                    details,
                    interactive.then_some(action),
                    selected,
                    keyboard && cursor,
                ));
            }
            if interactive && !item.linked {
                cell = self.drag_row(cell, i, n, cx);
            }
            cell = cell.on_click(cx.listener(move |v, e: &ClickEvent, w, cx| {
                cx.stop_propagation();
                let m = e.modifiers();
                v.row_click(i, n, m, e.click_count() == 2, w, cx);
            }));
        }
        cell.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                v.popup(Menu::Row(i, n), e.position, w, cx);
            }),
        )
    }

    fn tree_row(
        &self,
        i: usize,
        n: usize,
        keyboard: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.t;
        let pane = &self.panes[i];
        let mut cell = row()
            .id(("node", n))
            .relative()
            .w_full()
            .h(px(TREE_HEIGHT))
            .rounded(px(5.))
            .gap(px(3.))
            .pr(px(4.))
            .cursor_pointer();
        let Some(place) = &pane.location else {
            return cell;
        };
        let Some(node) = place.tree_row(n) else {
            return cell;
        };
        let selected = place.path() == node.path;
        let focus = i == self.active && pane.tree_cursor == Some(n);
        let more = if node.expanded {
            pane.more_command(Some(n))
        } else {
            None
        };
        let name = if node.leaf.is_empty() {
            place
                .archive()
                .map(|a| caption(leaf(a.label())))
                .unwrap_or_else(|| "此电脑".into())
        } else {
            caption(node.leaf)
        };
        let action = Action::Pane(i, PaneCmd::TreeOpen(n));
        cell = cell
            .pl(px((node.depth.min(5) * 10) as f32))
            .when(selected, |c| c.bg(t.tint))
            .when(focus, |c| c.border_1().border_color(t.accent))
            .when(!selected, |e| e.hover(move |s| s.bg(t.hover)))
            .when(node.has_children, |c| {
                c.child(
                    self.button(
                        cx,
                        Action::Pane(i, PaneCmd::TreeToggle(n)),
                        if node.expanded { "down" } else { "right" },
                        "",
                        Kind::Plain,
                    )
                    .size(px(20.)),
                )
            })
            .when(!node.has_children, |c| {
                c.child(div().w(px(20.)).flex_none())
            })
            .child(icon(
                "folder",
                14.,
                if selected { t.accent } else { t.muted },
            ))
            .child(
                label(name.clone(), if selected { t.accent } else { t.secondary })
                    .text_size(px(12.))
                    .flex_1(),
            )
            .when_some(more, |e, page| {
                e.child(
                    self.button(cx, Action::Pane(i, page), "more", "", Kind::Plain)
                        .size(px(21.)),
                )
            });
        if self.form.is_none() && self.menu.is_none() {
            cell = cell.child(self.ax.tree_item(
                format!("{} {name}", side(i)),
                action,
                node,
                selected,
                keyboard && focus,
            ));
        }
        cell.on_click(cx.listener(move |v, _, w, cx| {
            cx.stop_propagation();
            v.act(action, w, cx);
        }))
    }
}
