use super::*;
use transfer::conflict_label;

pub(super) const TITLE_HEIGHT: f32 = 46.;

fn progress_description(progress: &Progress) -> String {
    // A count belongs to one phase. Keep it before the potentially long
    // member name so a narrow window still distinguishes write from verify.
    let phase = activity::phase(&progress.phase);
    let current = activity::current(progress);
    let quantities = activity::quantities(progress);
    let mut parts = Vec::with_capacity(3);
    if !progress.phase.is_empty() && phase != progress.phase {
        parts.push(phase);
    }
    if let Some(count) = quantities.as_deref() {
        parts.push(count);
    }
    if let Some(text) = current.as_deref()
        && !parts.contains(&text)
    {
        parts.push(text);
    }
    parts.join("  ·  ")
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn transfer_progress_keeps_phase_counts_and_the_literal_member_name() {
    let mut progress = Progress {
        phase: "verifying-files".into(),
        message: "report.txt".into(),
        work: Some(qzip_core::engine::ProgressWork {
            items_done: 2,
            items_total: 3,
            bytes_done: None,
            bytes_total: None,
        }),
        ..Default::default()
    };
    assert_eq!(
        progress_description(&progress),
        "正在校验  ·  2 / 3 项  ·  report.txt"
    );
    progress.phase = "publishing-files".into();
    assert!(progress_description(&progress).starts_with("写入结果"));
    assert!(progress_description(&Progress::default()).is_empty());
}

pub(super) fn side(i: usize) -> &'static str {
    if i == 0 { "左侧" } else { "右侧" }
}

impl Action {
    fn hint(self) -> &'static str {
        use PaneCmd::*;
        match self {
            Self::Menu(Menu::Pane(_)) => "更多操作",
            Self::Menu(Menu::History(_)) => "历史位置",
            Self::Pane(_, cmd) => match cmd {
                Back => "后退  Alt+←",
                Forward => "前进  Alt+→",
                Parent => "上一级  Alt+↑",
                LeaveArchive(_) => "回到本地文件夹  Alt+↑",
                Refresh => "刷新  Ctrl+R",
                Stop => "停止读取",
                Tree => "目录树",
                Find => "搜索  Ctrl+F",
                CloseSearch => "结束搜索  Esc",
                ChooseFolder => "选择文件夹",
                ChooseArchive => "打开压缩包  Ctrl+O",
                Credentials => "密码与文件名编码",
                Error => "查看详情",
                Inspect(_) => "查看或编辑链接",
                TreeToggle(_) => "展开或折叠",
                TreeMore(_, _) => "继续加载子目录  Ctrl+PageDown",
                _ => "",
            },
            Self::HideNotice => "关闭提示",
            Self::Details => "操作详情",
            Self::Form(FormCmd::Stream(StreamCmd::Edit(_))) => "修改输出文件名",
            _ => "",
        }
    }

    fn use_hint(self, text: &str) -> bool {
        // The archive root button collapses to an arrow in narrow windows.
        text.is_empty() || matches!(self, Self::Pane(_, PaneCmd::LeaveArchive(_)))
    }

    fn name(self, text: &str) -> String {
        let label = if self.use_hint(text) {
            self.hint()
        } else {
            text
        };
        match self {
            Self::Pane(i, _) | Self::Menu(Menu::Pane(i) | Menu::History(i) | Menu::Create(i)) => {
                format!("{} {label}", side(i))
            }
            _ => label.to_owned(),
        }
    }
}

impl Files {
    pub(super) fn button(
        &self,
        cx: &mut Context<Self>,
        action: Action,
        symbol: &'static str,
        text: impl Into<SharedString>,
        kind: Kind,
    ) -> Stateful<Div> {
        let t = self.t;
        let text = text.into();
        let name = match action {
            Action::Pane(i, PaneCmd::TreeToggle(n) | PaneCmd::TreeMore(n, _)) => {
                let node = self.panes[i].location.as_ref().and_then(|p| p.tree_row(n));
                match node {
                    Some(node) => {
                        let verb = if matches!(action, Action::Pane(_, PaneCmd::TreeMore(_, _))) {
                            "继续加载"
                        } else if node.expanded {
                            "折叠"
                        } else {
                            "展开"
                        };
                        let name = if node.leaf.is_empty() {
                            "根目录"
                        } else {
                            node.leaf
                        };
                        format!("{} {verb} {}", side(i), caption(name))
                    }
                    None => action.name(&text),
                }
            }
            Action::Pane(i, PaneCmd::Inspect(n)) => self.panes[i]
                .location
                .as_ref()
                .and_then(|p| p.item(n))
                .map_or_else(
                    || action.name(&text),
                    |item| format!("{} 查看链接 {}", side(i), caption(item.name)),
                ),
            _ => action.name(&text),
        };
        let generation = self.form_generation;
        let id = if matches!(action, Action::Form(_) | Action::Dismiss) {
            SharedString::from(format!("sheet-{generation}-{action:?}"))
        } else {
            SharedString::from(format!("button-{action:?}"))
        };
        let mut button = control(t, id, symbol, text.clone(), kind);
        let interactive = self.menu.is_none()
            && (self.form.is_some() == matches!(action, Action::Form(_) | Action::Dismiss)
                || matches!(action, Action::Cancel(_)));
        if !interactive {
            return button;
        }
        if self.busy() && !matches!(action, Action::Cancel(_)) {
            return button.child(self.ax.disabled_button(name));
        }
        button = self
            .ax
            .control(button, name, action, false, accesskit::Role::Button, cx)
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    w.prevent_default();
                    if !e.is_held
                        && !e.keystroke.modifiers.modified()
                        && generation == v.form_generation
                    {
                        v.act(action, w, cx);
                    }
                }
            }));
        if !self.busy() && action.use_hint(&text) && !action.hint().is_empty() {
            button = button.tooltip(move |_, cx| cx.new(|_| Hint(action.hint().into(), t)).into());
        }
        button.on_click(pointer_click(cx, move |v, e: &ClickEvent, w, cx| {
            cx.stop_propagation();
            if generation != v.form_generation {
                return;
            }
            if let Action::Menu(menu) = action {
                v.popup(menu, e.position(), w, cx);
            } else {
                v.act(action, w, cx);
            }
        }))
    }

    fn titlebar(&self, w: &Window, cx: &App) -> Div {
        let t = self.t;
        let mut bar = row()
            .flex_none()
            .h(px(TITLE_HEIGHT))
            .w_full()
            .bg(t.rail)
            .border_b_1()
            .border_color(t.line)
            .child(
                row()
                    .h_full()
                    .flex_1()
                    .pl(px(17.))
                    .gap(px(9.))
                    .window_control_area(WindowControlArea::Drag)
                    .child(brand(25., cx))
                    .child(
                        label("文件管理", t.ink)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(14.)),
                    )
                    .child(sub("qing-zip", t).font_family(BRAND_FONT)),
            );
        for (n, symbol, area) in [
            (0, "min", WindowControlArea::Min),
            (
                1,
                if w.is_maximized() { "restore" } else { "max" },
                WindowControlArea::Max,
            ),
            (2, "close", WindowControlArea::Close),
        ] {
            bar = bar.child(
                row()
                    .id(("sys", n as usize))
                    .w(px(46.))
                    .h_full()
                    .flex_none()
                    .justify_center()
                    .window_control_area(area)
                    .group("system")
                    .hover(move |s| {
                        s.bg(if n == 2 {
                            rgb(0xc42b1c).into()
                        } else {
                            t.pressed
                        })
                    })
                    .child(icon(symbol, 15., t.secondary).when(n == 2, |e| {
                        e.group_hover("system", |s| s.text_color(white()))
                    })),
            );
        }
        bar
    }

    pub(super) fn progress(&self, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let mut status = row().gap(px(10.)).h(px(34.)).w_full();
        if let Some(job) = &self.running {
            let progress = &job.progress;
            let detail = progress_description(progress);
            let cancelling = job.control.cancelling();
            let percent = activity::current_percent(progress).filter(|_| !cancelling);
            let mut spoken = format!("{}  {detail}", job.label);
            if cancelling {
                spoken.push_str("  正在取消");
            } else if let Some(value) = percent {
                spoken.push_str(&format!("  {value}%"));
            }
            status = status.child(label(job.label, t.ink).flex_none()).child(
                sub(detail, t)
                    .flex_1()
                    .relative()
                    .child(self.ax.text(spoken, accesskit::Role::Label)),
            );
            if let Some(percent) = percent {
                status = status
                    .child(div().flex_none().w(px(84.)).child(activity::meter(
                        &self.ax,
                        activity::phase(&progress.phase).into(),
                        Some(percent),
                        t,
                        t.accent,
                    )))
                    .child(label(format!("{percent}%"), t.accent).flex_none());
            }
            status = if cancelling {
                status.child(sub("正在取消…", t).flex_none())
            } else {
                status.child(self.button(cx, Action::Cancel(job.id), "close", "取消", Kind::Subtle))
            };
        }
        status
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let i = self.active;
        let source = self.panes[i].location.as_ref();
        let target = self.panes[1 - i].location.as_ref();
        let source_archive = source.and_then(Place::archive).is_some();
        let target_archive = target.and_then(Place::archive).is_some();
        let mut bar = row()
            .w_full()
            .flex_none()
            .px(px(15.))
            .gap(px(9.))
            .h(px(59.))
            .bg(t.rail)
            .border_t_1()
            .border_color(t.line);
        if self.form.is_none() {
            if self.running.is_some() {
                return bar.child(self.progress(cx));
            }
            if self.choosing {
                return bar.child(sub("请稍候…", t));
            }
        }
        let selected = self.panes[i].selected_count();
        let valid = selected > 0 && self.panes.iter().all(|p| p.ready().is_ok());
        let copy = match (source_archive, target_archive) {
            (true, true) => "复制到压缩包",
            (true, false) => "解压",
            (false, true) => "添加到压缩包",
            _ => "复制",
        };
        if source
            .and_then(Place::local)
            .is_some_and(|b| !b.path().is_empty())
        {
            bar = bar.child(self.button(
                cx,
                Action::Menu(Menu::Create(i)),
                "plus",
                "新建",
                Kind::Plain,
            ));
        }
        bar = bar.child(sub("同名时", t).flex_none()).child(self.button(
            cx,
            Action::Menu(Menu::Conflict),
            "down",
            conflict_label(self.overwrite),
            if self.overwrite == "overwrite" {
                Kind::Danger
            } else {
                Kind::Subtle
            },
        ));
        if !source_archive && target_archive {
            let checked = preferences::add_preserve(cx);
            bar = bar.child(
                row()
                    .id("preserve")
                    .relative()
                    .gap(px(7.))
                    .cursor_pointer()
                    .child(checkbox(t, checked))
                    .child(sub("保留来源访问时间", t))
                    .child(self.ax.target_as(
                        "保留来源访问时间".into(),
                        Action::Preserve,
                        checked,
                        accesskit::Role::CheckBox,
                    ))
                    .on_click(cx.listener(|v, _, w, cx| v.act(Action::Preserve, w, cx))),
            );
        }
        bar = bar.child(space()).child(
            row()
                .gap(px(6.))
                .flex_none()
                .pr(px(5.))
                .child(label(side(i), t.accent))
                .child(icon("right", 14., t.muted))
                .child(label(side(1 - i), t.secondary)),
        );
        if !source_archive {
            bar = bar.child(
                self.button(cx, Action::Transfer(true), "", "移动", Kind::Subtle)
                    .when(!valid, |e| e.opacity(0.55)),
            );
        }
        bar.child(
            self.button(
                cx,
                Action::Transfer(false),
                if i == 0 { "right" } else { "left" },
                copy,
                Kind::Primary,
            )
            .when(!valid, |e| e.opacity(0.6)),
        )
    }

    fn notice_bar(&self, message: &str, error: bool, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let tone = if error { t.gold } else { t.secondary };
        let text = caption(message.lines().next().unwrap_or(""));
        let role = if error {
            accesskit::Role::Alert
        } else {
            accesskit::Role::Status
        };
        row()
            .flex_none()
            .h(px(39.))
            .w_full()
            .gap(px(10.))
            .px(px(13.))
            .border_t_1()
            .border_color(t.line)
            .child(icon("info", 16., tone))
            .child(
                label(text.clone(), tone)
                    .relative()
                    .flex_auto()
                    .child(self.ax.text(text, role)),
            )
            .when_some(self.output_here(), |bar, (id, _)| {
                bar.child(self.button(cx, Action::LocateOutput(id), "", "定位结果", Kind::Plain))
            })
            .child(self.button(cx, Action::Details, "", "详情", Kind::Plain))
            .child(self.button(cx, Action::HideNotice, "close", "", Kind::Plain))
    }
}

impl Render for Files {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.refresh(self.hwnd, self.t, w, cx);
        if t != self.t {
            self.t = t;
            let inputs = self.panes.iter().flat_map(|p| [&p.path, &p.search]);
            for field in inputs.chain(self.form.iter().flat_map(|f| &f.fields)) {
                field.update(cx, |f, c| f.theme(t, c));
            }
        }
        self.width = w.viewport_size().width.into();
        self.height = w.viewport_size().height.into();
        self.ax.begin();
        let mut root = base(t)
            .track_focus(&self.focus)
            .key_context("FileManager")
            .tab_group()
            .on_key_down(cx.listener(Self::key))
            .child(self.titlebar(w, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .min_w_0()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.pane(0, w, cx))
                    .child(div().w(px(1.)).flex_none().bg(t.edge))
                    .child(self.pane(1, w, cx)),
            );
        if let Some(notice) = &self.notice {
            if notice.text.is_empty() {
                root = root.child(self.notice_bar(&notice.selection_note(), notice.warning, cx));
            } else {
                root = root.child(self.notice_bar(&notice.text, notice.warning, cx));
            }
        }
        root = root.child(self.toolbar(cx));
        // A field lives for one sheet. Detached window focus listeners would
        // outlive it and accumulate on every open and close.
        if let Some(form) = &mut self.form {
            form.focused = form
                .fields
                .iter()
                .position(|field| field.read(cx).focused(w));
        }
        if let Some(form) = &self.form {
            root = root.child(self.draw_sheet(form, cx));
        }
        if let Some(menu) = &self.menu {
            root = root.child(self.draw_menu(menu, cx));
        }
        root.child(self.ax.finish(w, cx))
    }
}
