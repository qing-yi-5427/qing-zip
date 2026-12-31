use super::*;
use qing_model::ColumnSpec;
mod columns;
mod controls;
mod layout;
mod rows;
mod totals;
mod viewport;
mod zoom;
pub(super) use columns::SortHeader;
pub(super) use layout::ColumnView;
use layout::Layout;
pub(super) use viewport::Viewport;

impl Work {
    pub(super) fn directory(&mut self, cx: &mut Context<Self>) -> Div {
        let detail = self.tab_mut().and_then(|t| t.selection_detail(cx));
        let tab = self.tab().unwrap();
        let b = tab.browser();
        let t = self.t;
        let width = self.body_width();
        let mut body = col().size_full().overflow_hidden();
        if self.prefs.toolbar != "hidden" {
            body = body.child(self.toolbar(tab, width, cx));
        }
        body = body.child(self.pathbar(tab, width, cx));
        // A temporary banner shifts every row under the pointer. Automatic
        // refresh already has a status bar. Only reserve a banner for
        // persistent warnings or a numbered listing that already has one.
        let refreshing = self.refreshing_directory(tab);
        if (tab.stale && !refreshing) || tab.numbered() {
            let message = if refreshing {
                "正在刷新目录…".to_owned()
            } else if tab.stale {
                "归档已变更，刷新后再操作".to_owned()
            } else {
                navigation::numbered_notice(tab.data.listing.details.conflicts.len())
            };
            body = body.child(
                row()
                    .w_full()
                    .bg(t.surface)
                    .px(px(20.))
                    .h(px(36.))
                    .gap(px(8.))
                    .flex_none()
                    .child(icon(
                        "info",
                        15.,
                        if refreshing { t.accent } else { t.gold },
                    ))
                    .child(self.ax.text(message.clone(), accesskit::Role::Label))
                    .child(label(
                        message,
                        if refreshing { t.secondary } else { t.gold },
                    ))
                    .child(space())
                    .when(!refreshing, |bar| {
                        bar.child(
                            self.plain(
                                cx,
                                if tab.stale {
                                    Action::Refresh
                                } else {
                                    Action::Properties
                                },
                                "",
                                if tab.stale { "刷新" } else { "查看详情" },
                            )
                            .h(px(28.)),
                        )
                    }),
            );
        }
        if b.is_empty() {
            return body.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(icon(
                        if b.query().is_empty() {
                            "folder"
                        } else {
                            "search"
                        },
                        38.,
                        t.muted,
                    ))
                    .child(label(
                        if b.query().is_empty() {
                            "文件夹为空"
                        } else {
                            "没有匹配的文件"
                        },
                        t.secondary,
                    ))
                    .when(!b.query().is_empty(), |e| {
                        e.child(self.button(cx, Action::Clear, "", "清除搜索", Kind::Active))
                    }),
            );
        }
        let fields = Layout::new(
            &self.prefs.columns,
            self.prefs.fit_columns,
            width,
            &tab.horizontal,
        );
        let track = fields.track;
        let icons = tab.icons;
        let ncol = tab.columns(width);
        let rows = b.len().div_ceil(ncol);
        tab.update_grid(
            ncol,
            if icons {
                tab.icon_size as f32
            } else {
                t.row_height(self.prefs.density == "compact")
            },
        );
        let mut inner = col().flex_1().min_h_0().w_full().relative();
        if !icons {
            inner = inner.child(self.headers(tab, &fields, cx));
        }
        let list = uniform_list(
            ("archive", tab.id),
            rows,
            cx.processor(move |v, range: std::ops::Range<usize>, w, cx| {
                if icons {
                    v.gallery_range(range.clone(), ncol, w, cx);
                }
                // A keyboard cursor may be unselected, and a selection may
                // outlive its viewport. Report only the active visible row.
                let cursor = if v.root.is_focused(w)
                    && v.scope_active(0)
                    && !v.find_focused
                    && v.tree_cursor.is_none()
                {
                    v.tab()
                        .filter(|tab| !tab.pending)
                        .and_then(|tab| tab.browser().cursor())
                } else {
                    None
                };
                range
                    .map(|i| {
                        if icons {
                            v.tiles(i, ncol, cursor, cx).into_any_element()
                        } else {
                            v.detail(i, &fields, cursor, w, cx).into_any_element()
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(tab.scroll.clone())
        .flex_1()
        .min_h_0()
        .w_full();
        inner = inner.child(
            col()
                .relative()
                .min_h_0()
                .flex_1()
                .child(list)
                .child(scrollbar(&self.scroll_drag, tab.scroll.clone(), t, cx)),
        );
        if !icons {
            if track.max > 0. {
                inner = inner.child(self.horizontal_bar(track, cx));
            }
            inner = inner.child(self.column_events(tab.id, track, cx));
        }
        inner = inner.child(self.icon_wheel(tab.id, cx));
        body = body.child(inner);
        if b.selection_len() > 0 {
            let count = b.selection_len();
            let mut strip = row()
                .flex_none()
                .w_full()
                .h(px(44.))
                .px(px(14.))
                .bg(t.surface)
                .border_t_1()
                .border_color(t.line)
                .gap(px(4.))
                .child(
                    self.plain(cx, Action::ClearSelection, "close", "")
                        .size(px(26.)),
                )
                .child(label(format!("已选 {count} 项"), t.accent).flex_none())
                .when_some(detail, |bar, size| {
                    let summary = format!("已选 {count} 项，{size}");
                    bar.when(self.scope_active(0), |el| {
                        el.child(self.ax.text(summary, accesskit::Role::Label))
                    })
                    .child(label(size, t.muted).ml(px(5.)).text_size(px(12.)))
                })
                .child(space());
            if width >= 660. {
                strip = strip.child(self.plain(cx, Action::CopyFiles, "copy", "复制"));
                if count == 1 {
                    strip = strip.child(self.plain(
                        cx,
                        Action::Enter,
                        "eye",
                        if tab.one().is_ok_and(|r| r.is_dir) {
                            "打开"
                        } else {
                            "预览"
                        },
                    ));
                }
            }
            if tab.editable() {
                if count == 1 {
                    strip = strip.child(self.plain(cx, Action::Rename, "edit", "重命名"));
                }
                strip = strip.child(self.button(cx, Action::Delete, "trash", "删除", Kind::Danger));
            }
            strip = strip.child(self.plain(cx, Action::Menu(Menu::Selection), "more", ""));
            body = body.child(strip);
        }
        body
    }
}
