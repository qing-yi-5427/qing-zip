use super::*;

impl BatchWindow {
    pub(super) fn button(
        &self,
        cx: &mut Context<Self>,
        action: Action,
        symbol: &'static str,
        caption: &str,
        kind: Kind,
    ) -> Stateful<Div> {
        let accessible = if caption.is_empty() {
            match action {
                Action::Secret(i) if self.passwords.contains_key(&i) => "修改本次密码",
                Action::Secret(_) => "设置本次密码",
                Action::Remove(_) => "从批次中移除",
                Action::Pick => "选择文件夹",
                Action::EnterPath => "输入路径  Ctrl+L",
                Action::Previous => "查看上批结果",
                _ => "打开",
            }
        } else {
            caption
        };
        let t = self.t;
        let (selected, role) = match action {
            Action::Mode(mode) => (self.mode == mode, accesskit::Role::Tab),
            Action::Settings(tab) if self.advanced() => {
                (self.deep_form.tab == Some(tab), accesskit::Role::Tab)
            }
            Action::Policy(policy) => (self.policy == policy, accesskit::Role::Tab),
            _ => (false, accesskit::Role::Button),
        };
        let id = SharedString::from(format!("batch-{action:?}"));
        let button = control(t, id, symbol, caption.to_owned(), kind);
        let mut item = self
            .ax
            .control(button, accessible.into(), action, selected, role, cx)
            .on_key_down(cx.listener(move |v, event: &KeyDownEvent, w, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    w.prevent_default();
                    if !event.is_held && !event.keystroke.modifiers.modified() {
                        v.act(action, w, cx)
                    }
                }
            }))
            .on_click(pointer_click(cx, move |v, _, w, cx| {
                cx.stop_propagation();
                v.act(action, w, cx)
            }));
        if caption.is_empty() {
            let hint = accessible.to_owned();
            item = item.tooltip(move |_, cx| cx.new(|_| Hint(hint.clone().into(), t)).into());
        }
        item
    }

    pub(super) fn field(&self, secret: bool, w: &Window, cx: &App) -> Div {
        let field = if secret {
            &self.secret
        } else {
            &self.destination
        };
        let focused = field.read(cx).focused(w);
        let t = self.t;
        row()
            .relative()
            .flex_1()
            .h(px(34.))
            .bg(t.bg)
            .border_1()
            .border_color(if focused { t.accent } else { t.edge })
            .rounded(px(7.))
            .px(px(10.))
            .gap(px(8.))
            .child(icon(if secret { "key" } else { "folder" }, 16., t.muted))
            .child(div().flex_1().min_w_0().child(field.clone()))
            .child(
                self.ax.target_as(
                    if !secret {
                        "保存到"
                    } else if self.mode != Mode::Deep {
                        "本次密码"
                    } else if self.edit.is_some() {
                        "本批选中的原包密码"
                    } else {
                        "当前成员密码"
                    }
                    .into(),
                    Action::Focus(secret),
                    focused,
                    if secret {
                        accesskit::Role::PasswordInput
                    } else {
                        accesskit::Role::TextInput
                    },
                ),
            )
    }

    pub(super) fn len(&self) -> usize {
        if let Some(vault) = &self.vault {
            vault.len()
        } else if let Some(review) = &self.review {
            if self.mode == Mode::Deep {
                review.entries().len()
            } else {
                review.conflicts().len()
            }
        } else if let Some(group) = self.group() {
            group.visible_count()
        } else if let Some(report) = &self.report {
            report.entries.len()
        } else {
            self.inputs.len()
        }
    }

    pub(super) fn entry_path(&self, i: usize) -> Option<&str> {
        if let Some(report) = &self.report {
            report.entries.get(i).map(|e| e.path.as_str())
        } else {
            self.inputs.get(i).map(String::as_str)
        }
    }

    fn heading(&self, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let heading = if self.vault.is_some() {
            "选择密码"
        } else if self.advanced() {
            "深度解压设置"
        } else if self.review.is_some() {
            if self.mode == Mode::Deep {
                "确认深度解压"
            } else {
                "确认替换"
            }
        } else if matches!(self.task, Some(Task::Run | Task::Deep)) {
            "正在处理"
        } else {
            match self.edit {
                Some(Edit::New) => "批量处理",
                Some(Edit::Resume) => "继续批次",
                Some(Edit::Skipped) => "重试跳过项",
                Some(Edit::Failed) => "重试失败项",
                None if self.report.as_ref().is_some_and(|r| r.restored()) => "恢复批次",
                None => "批量结果",
            }
        };
        let count = if self.review.is_some() || self.vault.is_some() {
            self.len()
        } else if let Some(report) = self.report.as_deref() {
            let s = &report.summary;
            match self.edit {
                Some(Edit::Skipped) => s.retryable_skips,
                Some(Edit::Failed) => s.failed + s.awaiting_review,
                Some(Edit::Resume) => s.pending,
                _ => self.len(),
            }
        } else {
            self.len()
        };
        let mut bar = row()
            .flex_none()
            .w_full()
            .h(px(68.))
            .px(px(22.))
            .gap(px(9.))
            .child(
                title(heading, t).relative().child(
                    self.ax
                        .text(format!("{heading}    {count} 项"), accesskit::Role::Heading),
                ),
            )
            .child(sub(format!("{count} 项"), t))
            .child(space());
        if self.drafting() {
            let mut modes = row().rounded(px(9.)).p(px(3.)).gap(px(2.)).bg(t.surface);
            for mode in [Mode::Test, Mode::Extract, Mode::Smart, Mode::Deep] {
                let button = self.button(
                    cx,
                    Action::Mode(mode),
                    "",
                    mode.label(),
                    if mode == self.mode {
                        Kind::Active
                    } else {
                        Kind::Plain
                    },
                );
                modes = modes.child(button.h(px(29.)));
            }
            bar = bar.child(modes);
        } else if !self.advanced() && self.vault.is_none() && self.review.is_none() {
            bar = bar.child(label(self.mode.label(), t.secondary));
        }
        bar
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let mut bar = row()
            .flex_none()
            .gap(px(5.))
            .px(px(14.))
            .h(px(45.))
            .w_full();
        if self.drafting() {
            bar = bar
                .child(self.button(cx, Action::Add, "plus", "添加压缩包", Kind::Plain))
                .child(self.button(cx, Action::Paste, "copy", "粘贴路径", Kind::Plain))
                .child(self.button(cx, Action::EnterPath, "edit", "", Kind::Plain))
                .when(cx.try_global::<LatestBatch>().is_some(), |s| {
                    s.child(self.button(cx, Action::Previous, "history", "上批结果", Kind::Plain))
                })
                .child(space());
            if !self.inputs.is_empty() {
                if self.mode == Mode::Deep {
                    let text = if self.destination.read(cx).value().is_empty() {
                        "留空时保存到各原包所在目录"
                    } else {
                        "分卷归并，独立目录自动编号"
                    };
                    bar = bar.child(sub(text, t));
                }
                bar = bar.child(self.button(cx, Action::Clear, "", "清空列表", Kind::Plain));
            }
        } else {
            let text = if self.review.is_some() {
                if self.mode == Mode::Deep {
                    "请核对本批来源和输出位置。分卷归并后使用同一目录。".into()
                } else {
                    "请逐项核对来源和将被替换的文件。".into()
                }
            } else if self.vault.is_some() {
                if self.mode == Mode::Deep && self.edit.is_some() {
                    "选择一条已知密码，仅用于本批选中的原包。".into()
                } else {
                    "选择一条已知密码，仅用于当前项。".into()
                }
            } else if matches!(self.task, Some(Task::Run | Task::Deep | Task::Review)) {
                activity::current(&self.progress.latest)
                    .unwrap_or_else(|| self.progress.text.clone())
            } else if self.group().is_some() {
                self.group_heading()
            } else if let Some(report) = &self.report {
                match self.edit {
                    Some(Edit::Resume) => format!(
                        "只继续 {} 个未开始的压缩包，已处理和中断的项目保持原样。",
                        report.summary.pending
                    ),
                    Some(Edit::Failed) => "只重试失败的压缩包，保留此前成功的输出。".into(),
                    Some(Edit::Skipped) => "只重试已核对的跳过项。本次重试不保存续跑记录。".into(),
                    _ => report.summary.to_string(),
                }
            } else {
                String::new()
            };
            // A changing file name is useful on request, but announcing
            // every progress update would interrupt the current control.
            let text = caption(&text);
            bar = bar.child(
                label(text.clone(), t.secondary)
                    .px(px(8.))
                    .relative()
                    .when(!text.is_empty(), |line| {
                        line.child(self.ax.text(text, accesskit::Role::Label))
                    }),
            );
        }
        bar
    }
}

impl Render for BatchWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        {
            let palette = self.theme.refresh(self.hwnd, self.t, w, cx);
            if self.t != palette {
                self.t = palette;
                for field in [&self.destination, &self.secret, &self.path_entry]
                    .into_iter()
                    .chain(self.deep_form.fields.iter())
                {
                    field.update(cx, |field, c| field.theme(palette, c));
                }
            }
        }
        let t = self.t;
        self.ax.scope(self.generation);
        let mut root = base(t)
            .track_focus(&self.root)
            .key_context("Batch")
            .tab_group()
            .on_key_down(cx.listener(Self::key));
        if let Some(view) = &self.outcomes {
            return root
                .child(self.outcome_page(view, cx))
                .child(self.ax.finish(w, cx));
        }
        root = root
            .on_drop(cx.listener(|v, d: &ExternalPaths, _, cx| {
                let parsed = d
                    .paths()
                    .iter()
                    .map(|p| p.to_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>();
                if let Some(items) = parsed {
                    v.add(items, cx)
                } else {
                    v.notice = "路径含无效字符，未添加这批文件。".into();
                    cx.notify();
                }
            }))
            .child(self.heading(cx))
            .child(divider(t))
            .child(if self.advanced() {
                self.advanced_tabs(cx)
            } else {
                self.toolbar(cx)
            })
            .child(divider(t))
            .child(if self.advanced() {
                self.advanced_body(w, cx).into_any_element()
            } else {
                self.list(cx)
            })
            .child(divider(t));
        if !self.notice.is_empty() || self.blocked {
            let message = if !self.notice.is_empty() {
                caption(&self.notice)
            } else if self.damaged {
                "续跑记录不完整。请先备份记录。".into()
            } else {
                "无法识别续跑记录，已保留原文件。".into()
            };
            let tip = message.clone();
            let role = if self.blocked {
                accesskit::Role::Alert
            } else {
                accesskit::Role::Status
            };
            root = root.child(
                row()
                    .id("batch-message")
                    .flex_none()
                    .w_full()
                    .px(px(20.))
                    .py(px(6.))
                    .gap(px(8.))
                    .child(icon("info", 16., t.gold))
                    .child(
                        fixed_text(message.clone(), t.secondary)
                            .flex_auto()
                            .text_size(px(12.))
                            .relative()
                            .child(self.ax.text(message, role)),
                    )
                    .tooltip(move |_, cx| cx.new(|_| Hint(tip.clone().into(), t)).into())
                    .when(self.damaged, |bar| {
                        bar.child(self.button(
                            cx,
                            Action::Backup,
                            "save",
                            "备份损坏记录",
                            Kind::Subtle,
                        ))
                    })
                    .when(self.blocked, |bar| {
                        bar.child(self.button(
                            cx,
                            Action::Reload,
                            "refresh",
                            "重新读取",
                            Kind::Plain,
                        ))
                    }),
            );
        }
        root.child(self.footer(w, cx)).child(self.ax.finish(w, cx))
    }
}
