use super::*;

impl Integration {
    pub(super) fn button(
        &self,
        cx: &mut Context<Self>,
        action: Action,
        symbol: &'static str,
        name: &str,
        kind: Kind,
    ) -> Stateful<Div> {
        let t = self.t;
        let button = control(
            t,
            SharedString::from(format!("integration-{action:?}")),
            symbol,
            name.to_owned(),
            kind,
        );
        if self.busy.is_some() {
            return button.opacity(0.5).cursor_default();
        }
        let accessible = match action {
            Action::Clear => "清除搜索",
            Action::Refresh => "刷新状态",
            _ => name,
        };
        let selected = matches!(action,Action::Page(page) if page==self.section);
        let role = if matches!(action, Action::Page(_)) {
            accesskit::Role::Tab
        } else {
            accesskit::Role::Button
        };
        self.ax
            .control(button, accessible.into(), action, selected, role, cx)
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    w.prevent_default();
                    cx.stop_propagation();
                    if !e.is_held && !e.keystroke.modifiers.modified() {
                        v.act(action, w, cx);
                    }
                }
            }))
            .on_click(pointer_click(cx, move |v, _, w, cx| {
                cx.stop_propagation();
                v.act(action, w, cx)
            }))
    }

    fn heading(&self, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let mut group = row().bg(t.surface).p(px(3.)).rounded(px(9.)).gap(px(2.));
        for (section, text) in [
            (Section::Shell, "右键菜单"),
            (Section::Associations, "文件关联"),
            (Section::Editor, "外部编辑器"),
        ] {
            group = group.child(
                self.button(
                    cx,
                    Action::Page(section),
                    "",
                    text,
                    if self.section == section {
                        Kind::Active
                    } else {
                        Kind::Plain
                    },
                )
                .h(px(29.)),
            );
        }
        row()
            .w_full()
            .flex_none()
            .h(px(68.))
            .gap(px(10.))
            .px(px(22.))
            .child(brand(25., cx))
            .child(title("系统集成", t))
            .child(space())
            .child(group)
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let dirty = self.catalog.dirty();
        let editor = self.section == Section::Editor;
        let mut actions = row().w_full().gap(px(6.));
        let mut text = match self.section {
            Section::Shell => "Windows 11 中可在“显示更多选项”里找到这些命令。".to_owned(),
            Section::Associations if dirty > 0 => format!(
                "已选 {} 项  ·  {} 项更改待保存",
                self.catalog.count(),
                dirty
            ),
            Section::Associations if !self.catalog.loaded() => "尚未读取文件关联。".into(),
            Section::Associations => format!("已注册 {} 种格式", self.catalog.count()),
            Section::Editor if self.settings.is_none() => {
                "当前配置只读，无法更改外部编辑器。".into()
            }
            Section::Editor if self.editor != self.original_editor => {
                "编辑器有未保存的更改。".into()
            }
            Section::Editor => "编辑时使用归档成员的工作副本。".into(),
        };
        if self.isolated && !editor {
            text = "隔离运行，未读取或更改 Windows 设置。".into();
        }
        if let Some(working) = self.busy {
            text = working.into();
        }
        let color = if dirty > 0 && self.section == Section::Associations {
            t.accent
        } else {
            t.secondary
        };
        actions = actions
            .child(
                fixed_text(text.clone(), color)
                    .text_size(px(12.))
                    .flex_auto()
                    .relative()
                    .child(self.ax.text(text, accesskit::Role::Status)),
            )
            .child(space());
        if editor && self.settings.is_some() && self.editor != self.original_editor {
            actions = actions
                .child(self.button(cx, Action::Revert, "", "撤销更改", Kind::Plain))
                .child(self.button(cx, Action::SaveEditor, "save", "保存编辑器", Kind::Primary));
        } else if self.section == Section::Associations && !self.isolated && dirty > 0 {
            actions = actions
                .child(self.button(cx, Action::Revert, "", "撤销更改", Kind::Plain))
                .child(self.button(cx, Action::Save, "save", "保存所选格式", Kind::Primary));
        } else {
            if !self.isolated && self.section == Section::Associations {
                actions = actions.child(self.button(
                    cx,
                    Action::Windows,
                    "pop",
                    "Windows 默认应用",
                    Kind::Plain,
                ));
            }
            if !self.isolated && !editor {
                actions =
                    actions.child(self.button(cx, Action::Refresh, "refresh", "刷新", Kind::Plain));
            }
            actions = actions.child(self.button(cx, Action::Close, "", "完成", Kind::Subtle));
        }
        let mut footer = col()
            .flex_none()
            .bg(t.surface)
            .px(px(22.))
            .py(px(14.))
            .gap(px(10.))
            .w_full();
        if !self.notice.is_empty() {
            let notice = caption(&self.notice);
            let role = if self.problem {
                accesskit::Role::Alert
            } else {
                accesskit::Role::Status
            };
            footer = footer.child(
                row()
                    .w_full()
                    .gap(px(8.))
                    .child(icon(
                        if self.problem { "info" } else { "check" },
                        16.,
                        if self.problem { t.gold } else { t.green },
                    ))
                    .child(
                        div()
                            .id("integration-notice")
                            .max_h(px(70.))
                            .overflow_y_scroll()
                            .flex_auto()
                            .text_color(t.secondary)
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .relative()
                            .child(notice.clone())
                            .child(self.ax.text(notice, role)),
                    ),
            );
        }
        footer.child(actions)
    }
}

impl Render for Integration {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.refresh(self.hwnd, self.t, w, cx);
        if t != self.t {
            self.t = t;
            self.search.update(cx, |f, c| f.theme(t, c));
        }
        self.ax.scope(self.generation);
        let root = base(t)
            .track_focus(&self.root)
            .key_context("Integration")
            .tab_group()
            .on_key_down(cx.listener(Self::key));
        if let Some(review) = self.review.as_ref() {
            return root
                .child(self.review(review, cx))
                .child(self.ax.finish(w, cx));
        }
        let view = match self.section {
            Section::Shell => self.shell(w, cx),
            Section::Associations => self.formats(w, cx),
            Section::Editor => self.editor(cx),
        };
        root.child(self.heading(cx))
            .child(divider(t))
            .child(view)
            .child(divider(t))
            .child(self.footer(cx))
            .child(self.ax.finish(w, cx))
    }
}
