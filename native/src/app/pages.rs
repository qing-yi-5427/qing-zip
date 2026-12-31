use super::*;
mod settings;

mod catalog;
use catalog::{TOOLS, Tool, VOLUMES, normalize};

/// A pointer gesture, menu and accessibility request all refer to the
/// displayed row. Never interpret a stale index in a newer list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RecentTarget {
    page: Page,
    version: u64,
    index: usize,
}

impl RecentTarget {
    pub(super) fn path(self, work: &Work) -> Option<&str> {
        if work.form.is_some() {
            return None;
        }
        self.resolve(work.page, work.store.history_version(), &work.prefs.recent)
    }

    fn resolve(self, page: Page, version: u64, list: &[String]) -> Option<&str> {
        if page != self.page || version != self.version {
            return None;
        }
        list.get(self.index).map(String::as_str)
    }
}

// Keep short, familiar names for unique archives. A screen reader must
// distinguish two receipts named e.g. "资料.zip" in different directories.
fn recent_name(paths: &[String], index: usize, name: &str, folder: &str) -> String {
    if paths
        .iter()
        .enumerate()
        .any(|(i, other)| i != index && leaf(other).eq_ignore_ascii_case(leaf(&paths[index])))
    {
        format!("{name}  ·  {folder}")
    } else {
        name.to_owned()
    }
}

impl Work {
    pub(super) fn empty(
        &self,
        symbol: &'static str,
        heading: &'static str,
        body: &'static str,
    ) -> Div {
        let t = self.t;
        col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .min_h(px(128.))
            .child(icon(symbol, 34., t.muted))
            .child(
                fixed_text(heading, t.secondary)
                    .mt(px(6.))
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(sub(body, t))
    }
    pub(super) fn home(&self, w: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.t;
        let recent = !self.prefs.recent.is_empty();
        let roomy = self.height > 645.;
        let logo = if roomy { 70. } else { 52. };
        let mut content = col()
            .w_full()
            .max_w(px(700.))
            .items_center()
            .gap(px(13.))
            .px(px(22.))
            .child(brand(logo, cx));
        if let Some(job) = self
            .jobs
            .iter()
            .find(|j| j.running() && j.operation == "list")
        {
            content = content
                .child(title("正在读取目录", t))
                .child(sub(caption(leaf(&job.path)), t))
                .child(self.button(cx, Action::Cancel(job.id), "", "取消", Kind::Subtle));
        } else {
            content = content
                .child(
                    fixed_text("拖入文件或压缩包", t.ink)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(if roomy { 24. } else { 21. }))
                        .line_height(px(36.)),
                )
                .child(
                    row()
                        .gap(px(10.))
                        .mt(px(5.))
                        .child(
                            forms::DropZone::Open.bind(
                                self.button(cx, Action::Open, "open", "打开压缩包", Kind::Primary)
                                    .h(px(39.))
                                    .px(px(20.)),
                                t.fill.opacity(0.82),
                                cx,
                            ),
                        )
                        .child(
                            forms::DropZone::Pack.bind(
                                self.button(
                                    cx,
                                    Action::Create,
                                    "create",
                                    "新建压缩包",
                                    Kind::Subtle,
                                )
                                .h(px(39.))
                                .px(px(20.)),
                                t.selection,
                                cx,
                            ),
                        ),
                )
                .child(
                    row()
                        .gap(px(2.))
                        .child(
                            self.plain(cx, Action::SmartOpen, "", "智能选择")
                                .text_color(t.secondary),
                        )
                        .child(vline(t))
                        .child(
                            self.plain(cx, Action::OpenPath, "", "从路径打开")
                                .text_color(t.secondary),
                        ),
                );
        }
        if recent {
            content = content
                .child(
                    row()
                        .w_full()
                        .mt(px(if roomy { 22. } else { 4. }))
                        .child(label("最近打开", t.secondary).font_weight(FontWeight::SEMIBOLD))
                        .child(space())
                        .child(self.plain(cx, Action::Page(Page::Recent), "", "全部记录")),
                )
                .child(self.recent_list(if roomy { 4 } else { 2 }, w, cx));
        } else {
            content = content.child(
                row()
                    .mt(px(if roomy { 34. } else { 13. }))
                    .gap(px(8.))
                    .child(self.plain(cx, Action::Tool("batch"), "tasks", "批量处理"))
                    .child(self.plain(cx, Action::Tool("files"), "dual", "双栏管理"))
                    .child(self.plain(cx, Action::Tool("hash"), "hash", "文件校验")),
            );
        }
        let items = col()
            .id("home")
            .size_full()
            .overflow_y_scroll()
            .items_center()
            .py(px(22.))
            .child(space())
            .child(content.flex_none())
            .child(space().min_h(px(16.)));
        self.home_scroll.wrap("home-area", items, t, cx).flex_1()
    }
    pub(super) fn recent(&self, w: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.t;
        let mut body = col()
            .id("recent")
            .size_full()
            .overflow_y_scroll()
            .p(px(33.))
            .gap(px(18.));
        body = body.child(
            row()
                .child(title("最近打开", t))
                .child(space())
                .when(!self.prefs.recent.is_empty(), |e| {
                    e.child(self.plain(cx, Action::ClearRecent, "trash", "清空记录"))
                }),
        );
        if self.prefs.recent.is_empty() {
            body = body.child(self.empty(
                "history",
                "还没有打开过压缩包",
                "最近打开的 12 个压缩包会保留在这里。",
            ));
        } else {
            body = body.child(self.recent_list(12, w, cx));
        }
        self.recent_scroll.wrap("recent-area", body, t, cx).flex_1()
    }
    fn recent_list(&self, n: usize, w: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let mut list = col().w_full().flex_none();
        // Keep the innermost directory visible when the archives have the
        // same name. Reserve the row padding, icon, two gaps and trailing action.
        let row_width = if self.page == Page::Home {
            self.body_width().min(700.) - 44.
        } else {
            self.body_width() - 66.
        };
        let folder_width = px((row_width - 20. - 22. - 24. - 36.).max(40.));
        for (i, path) in self.prefs.recent.iter().take(n).enumerate() {
            let target = RecentTarget {
                page: self.page,
                version: self.store.history_version(),
                index: i,
            };
            let name = caption(leaf(path));
            let folder = caption(&parent(path));
            let accessible = recent_name(&self.prefs.recent, i, &name, &folder);
            let remove = (self.page == Page::Recent)
                .then(|| SharedString::from(format!("从记录中移除  ·  {accessible}")));
            let folder = display_path(folder.into(), folder_width, w);
            let item = row()
                .id(("recent-path", i))
                .relative()
                .w_full()
                .flex_none()
                .h(px(52.))
                .rounded(px(7.))
                .border_1()
                .border_color(t.accent.opacity(0.))
                .focus(move |s| s.border_color(t.accent))
                .px(px(9.))
                .gap(px(12.))
                .cursor_pointer()
                .hover(move |s| s.bg(t.surface))
                .child(file_icon(path, false, 22., t, cx))
                .child(
                    col()
                        .flex_auto()
                        .gap(px(1.))
                        .child(label(name, t.ink).w_full())
                        .child(sub(folder, t).w_full().truncate()),
                )
                .when(self.scope_active(0), |e| {
                    let address = SharedString::from(caption(path));
                    let e = e
                        .tooltip(move |_, cx| cx.new(|_| actions::Hint(address.clone(), t)).into());
                    self.ax.control(
                        e,
                        accessible,
                        Action::OpenRecent(target),
                        false,
                        accesskit::Role::Button,
                        cx,
                    )
                })
                .when_some(remove, |e, name| {
                    e.child(self.named_button(
                        cx,
                        Action::ForgetRecent(target),
                        "close",
                        "",
                        Kind::Plain,
                        Some(name),
                    ))
                })
                .when(self.page == Page::Home, |e| {
                    e.child(icon("right", 14., t.muted))
                })
                .on_key_down(cx.listener(move |v, event: &KeyDownEvent, w, cx| {
                    let key = &event.keystroke;
                    if matches!(key.key.as_str(), "space" | "enter") && !key.modifiers.modified() {
                        cx.stop_propagation();
                        w.prevent_default();
                        if !event.is_held && v.scope_active(0) {
                            v.act(Action::OpenRecent(target), w, cx);
                        }
                    }
                }))
                .on_click(pointer_click(cx, move |v, _, w, cx| {
                    if v.scope_active(0) {
                        v.act(Action::OpenRecent(target), w, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                        v.menu(Menu::Recent(target), e.position, w, cx)
                    }),
                );
            list = list.child(item);
        }
        list
    }
    pub(super) fn tools(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let query = normalize(self.tool_query(cx));
        let mut sheet = col()
            .size_full()
            .pt(px(30.))
            .px(px(32.))
            .gap(px(16.))
            .child(
                row().child(title("工具箱", t)).child(space()).child(
                    row()
                        .relative()
                        .gap(px(7.))
                        .bg(t.surface)
                        .rounded(px(7.))
                        .px(px(10.))
                        .h(px(34.))
                        .w(px(216.))
                        .child(icon("search", 16., t.muted))
                        .when_some(self.filters.as_ref(), |e, f| e.child(f.tools.clone()))
                        .child(self.ax.target_as(
                            "搜索工具".into(),
                            Action::Find,
                            self.find_focused,
                            accesskit::Role::TextInput,
                        ))
                        .when(!query.is_empty(), |e| {
                            e.child(self.plain(cx, Action::Clear, "close", "").size(px(20.)))
                        }),
                ),
            );
        // The search bar stays fixed. Only the results scroll with focus.
        let (list, count) = if self.scope_active(0) {
            self.ax.form_body(
                &self.tools_scroll.handle,
                w.focused(cx),
                w.viewport_size(),
                || self.tool_list(&query, cx),
            )
        } else {
            self.tool_list(&query, cx)
        };
        if count == 0 {
            sheet = sheet.child(
                self.empty(
                    "search",
                    "未找到工具",
                    "可以输入文件类型、算法名或操作名称。",
                )
                .relative()
                .child(self.ax.text("未找到工具".into(), accesskit::Role::Status))
                .child(self.plain(cx, Action::Clear, "", "显示全部工具")),
            );
        } else {
            if !query.is_empty() {
                sheet = sheet.relative().child(
                    self.ax
                        .text(format!("找到 {count} 个工具"), accesskit::Role::Status),
                );
            }
            sheet = sheet.child(self.tools_scroll.wrap("tools-area", list, t, cx).flex_1());
        }
        sheet
    }
    fn tool_list(&self, query: &str, cx: &mut Context<Self>) -> (Stateful<Div>, usize) {
        let t = self.t;
        let mut list = col()
            .id("toolbox")
            .flex_1()
            .overflow_y_scroll()
            .pr(px(14.))
            .pb(px(28.));
        let mut count = 0;
        if catalog::volumes(query) {
            count += 1;
            list = list.child(row().flex_none().child(self.button(
                cx,
                Action::Tool(VOLUMES.0),
                VOLUMES.1,
                VOLUMES.2,
                Kind::Active,
            )));
        }
        for &(name, tools) in TOOLS {
            let visible = tools
                .iter()
                .filter(|tool| tool.matches(query))
                .collect::<Vec<_>>();
            if visible.is_empty() {
                continue;
            }
            count += visible.len();
            list = list
                .child(
                    fixed_text(name, t.accent)
                        .relative()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.ax.text(name.into(), accesskit::Role::Heading))
                        .mt(px(16.))
                        .mb(px(8.)),
                )
                .child(divider(t));
            let columns = if self.body_width() >= 1090. {
                4
            } else if self.body_width() >= 830. {
                3
            } else if self.body_width() >= 474. {
                2
            } else {
                1
            };
            for pair in visible.chunks(columns) {
                let mut line = row().flex_none().w_full().gap(px(14.)).mt(px(6.));
                for Tool(id, symbol, text, _) in pair {
                    line = line.child(
                        row().flex_1().child(
                            self.button(cx, Action::Tool(id), symbol, *text, Kind::Plain)
                                .h(px(48.))
                                .w_full()
                                .justify_start()
                                .gap(px(12.))
                                .child(space())
                                .child(icon("right", 13., t.muted)),
                        ),
                    );
                }
                for _ in pair.len()..columns {
                    line = line.child(space());
                }
                list = list.child(line);
            }
        }
        (list, count)
    }

    pub(super) fn open_first_tool(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some() || self.page != Page::Tools {
            return;
        }
        let q = normalize(self.tool_query(cx));
        let first = self.next_id;
        if catalog::volumes(&q) {
            self.act(Action::Tool(VOLUMES.0), w, cx);
        } else if let Some(tool) = TOOLS
            .iter()
            .flat_map(|(_, tools)| tools.iter())
            .find(|t| t.matches(&q))
        {
            self.act(Action::Tool(tool.0), w, cx);
        }
        self.keep_tool_search(first);
    }

    // Enter can open a form or launch a report directly. Submitting the
    // form transfers the return target to that command's new job. Never
    // assign it to an earlier task if admission failed or work was reused.
    pub(super) fn keep_tool_search(&mut self, first: u64) {
        if self.page != Page::Tools {
            return;
        }
        if let Some(sheet) = &mut self.form {
            sheet.return_to_tool_search = true;
        } else if let Some(job) = self.jobs.last_mut()
            && job.id >= first
        {
            job.from_tool_search = true;
        }
    }
}

#[cfg(test)]
mod recent_tests {
    use super::{Page, RecentTarget, recent_name};

    #[test]
    fn duplicate_recent_labels_expose_their_own_folder() {
        let paths = [
            r"G:\个人\附件.zip".into(),
            r"G:\共享\附件.ZIP".into(),
            r"G:\共享\周报.7z".into(),
        ];
        assert_eq!(
            recent_name(&paths, 0, "附件.zip", r"G:\个人"),
            r"附件.zip  ·  G:\个人"
        );
        assert_eq!(
            recent_name(&paths, 1, "附件.ZIP", r"G:\共享"),
            r"附件.ZIP  ·  G:\共享"
        );
        assert_eq!(recent_name(&paths, 2, "周报.7z", r"G:\共享"), "周报.7z");
    }

    #[test]
    fn recent_commands_are_bound_to_the_page_row_and_displayed_version() {
        let target = RecentTarget {
            page: Page::Home,
            version: 1,
            index: 0,
        };
        let list = ["first.zip".to_string()];
        assert_eq!(target.resolve(Page::Home, 1, &list), Some("first.zip"));
        assert!(target.resolve(Page::Home, 1, &[]).is_none());
        assert!(target.resolve(Page::Recent, 1, &list).is_none());
        assert!(
            target
                .resolve(Page::Home, 2, &["second.zip".into()])
                .is_none()
        );
        assert!(target.resolve(Page::Home, 3, &list).is_none());
    }
}
