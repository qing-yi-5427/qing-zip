use super::*;

fn policy_label(value: Policy) -> &'static str {
    match value {
        Policy::Error => "报错",
        Policy::Rename => "自动改名",
        Policy::Skip => "跳过",
        Policy::Overwrite => "确认替换",
    }
}

fn can_cancel(task: Option<Task>, phase: &str, cancelled: bool) -> bool {
    matches!(task, Some(Task::Run | Task::Deep | Task::Review))
        && phase != "recycling"
        && !cancelled
}

impl BatchWindow {
    pub(super) fn footer(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let body = col()
            .flex_none()
            .w_full()
            .px(px(22.))
            .py(px(15.))
            .gap(px(11.))
            .bg(t.surface);
        if let Some(task) = self.task {
            return body.child(self.running(task, cx));
        }
        if let Some(confirmation) = self.confirmation {
            let (hint, action) = match confirmation {
                Confirmation::Continue(skip) => return self.group_confirm(body, Some(skip), cx),
                Confirmation::Discard => (
                    "只移除这条续跑记录，保留所有原包和已写入文件。",
                    "放弃此批次",
                ),
                Confirmation::End => ("结束当前深度解压会话，保留原包和恢复目录。", "结束会话"),
                Confirmation::Close => ("关闭后，尚未开始的检查或成员重试将无法继续。", "关闭窗口"),
            };
            return body.child(
                row()
                    .gap(px(7.))
                    .child(
                        label(hint, t.secondary)
                            .flex_auto()
                            .relative()
                            .child(self.ax.text(hint.to_owned(), accesskit::Role::Alert)),
                    )
                    .child(self.button(cx, Action::Back, "", "返回", Kind::Plain))
                    .child(self.button(cx, Action::Confirm, "", action, Kind::ConfirmDelete)),
            );
        }
        if self.typing_path {
            let focused = self.path_entry.read(cx).focused(w);
            let field = row()
                .relative()
                .flex_1()
                .h(px(34.))
                .bg(t.bg)
                .border_1()
                .border_color(if focused { t.accent } else { t.edge })
                .rounded(px(7.))
                .px(px(10.))
                .child(div().min_w_0().flex_1().child(self.path_entry.clone()))
                .child(self.ax.target_as(
                    "输入压缩包的完整路径".into(),
                    Action::FocusPath,
                    focused,
                    accesskit::Role::TextInput,
                ));
            return body.child(
                row()
                    .gap(px(7.))
                    .child(field)
                    .child(self.button(cx, Action::Back, "", "取消", Kind::Plain))
                    .child(self.button(cx, Action::AddTyped, "plus", "添加", Kind::Primary)),
            );
        }
        if self.vault.is_some() {
            return body.child(row().child(space()).child(self.button(
                cx,
                Action::Back,
                "back",
                "返回",
                Kind::Subtle,
            )));
        }
        if self.advanced() {
            let hint = if self.deep_form.tab == Some(Tab::Limits) {
                "上限适用于整批解压。"
            } else if self.edit.is_some() {
                "密码仅用于本批选中的原包。"
            } else {
                "密码仅用于当前选中的成员。"
            };
            return body.child(
                row()
                    .gap(px(7.))
                    .child(
                        sub(hint, t)
                            .relative()
                            .child(self.ax.text(hint.to_owned(), accesskit::Role::Label)),
                    )
                    .child(space())
                    .child(self.button(cx, Action::Back, "check", "完成", Kind::Primary)),
            );
        }
        if let Some(review) = &self.review {
            if self.mode == Mode::Deep {
                return self.group_confirm(body, None, cx);
            }
            let n = review.conflicts().len();
            let mut panel = body;
            if let Some(item) = review.conflicts().get(self.selected) {
                let mut paths = col().w_full().gap(px(2.));
                for (id, name, path) in [
                    ("review-source", "来源", item.source.as_ref()),
                    ("review-target", "替换", item.target.as_str()),
                ] {
                    paths = paths.child(
                        row().gap(px(9.)).child(sub(name, t).flex_none()).child(
                            div()
                                .id((id, self.selected))
                                .min_w_0()
                                .flex_auto()
                                .overflow_x_scroll()
                                .whitespace_nowrap()
                                .text_size(px(12.))
                                .text_color(t.secondary)
                                .child(caption(path)),
                        ),
                    );
                }
                panel = panel.child(paths);
            }
            // Keep approval away from the start button. A double-click on
            // "开始解压" must never also authorize a replacement.
            return panel.child(
                row()
                    .gap(px(8.))
                    .child(self.button(
                        cx,
                        Action::Approve,
                        "",
                        &format!("替换 {n} 个文件"),
                        Kind::ConfirmDelete,
                    ))
                    .child(sub("只替换已核对的同名文件", t))
                    .child(space())
                    .child(self.button(cx, Action::Back, "", "取消", Kind::Subtle)),
            );
        }
        if let Some(index) = self.secret_index {
            let name = self.entry_path(index).map(leaf).unwrap_or_default();
            return body
                .child(label(
                    format!("{}  ·  仅用于本次处理", caption(name)),
                    t.secondary,
                ))
                .child(
                    row()
                        .gap(px(6.))
                        .child(self.field(true, w, cx))
                        .child(self.button(cx, Action::Vault, "key", "密码本", Kind::Plain))
                        .child(self.button(cx, Action::Back, "", "取消", Kind::Plain))
                        .child(self.button(
                            cx,
                            Action::ApplySecret,
                            "check",
                            "确定",
                            Kind::Primary,
                        )),
                );
        }
        if let Some(edit) = self.edit {
            return body.child(self.options(edit, w, cx));
        }
        if let Some(report) = &self.report {
            if let Some(group) = self.group() {
                return body.child(self.group_footer(group, w, cx));
            }
            return body.child(self.receipt(report, cx));
        }
        body
    }

    pub(super) fn can_stop_after_current(&self) -> bool {
        self.task == Some(Task::Run)
            && !self.control.stopping()
            && self.progress.completed + 1 < self.progress.total
    }

    pub(super) fn can_cancel_current(&self) -> bool {
        can_cancel(
            self.task,
            &self.progress.latest.phase,
            self.control.cancelled(),
        )
    }

    fn running(&self, task: Task, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let p = &self.progress;
        let recycling = p.latest.phase == "recycling";
        let text = if recycling {
            if self.control.stopping() && p.completed + 1 < p.total {
                "回收完成后停止后续项".into()
            } else {
                "请等待回收完成".into()
            }
        } else if self.control.cancelled() {
            "正在安全取消…".into()
        } else if self.control.stopping() {
            "当前项结束后停止".into()
        } else {
            match task {
                Task::Review => "正在核对计划…".into(),
                Task::Read => "正在读取上次批次…".into(),
                Task::Dialog => "正在打开…".into(),
                Task::Write => "正在更新记录…".into(),
                Task::Run | Task::Deep if self.mode == Mode::Deep => "正在深度解压…".into(),
                Task::Run | Task::Deep => format!("已处理 {} / {} 项", p.completed, p.total),
            }
        };
        let mut content = col().gap(px(9.));
        let mut actions = row()
            .gap(px(8.))
            .child(
                label(text.clone(), t.secondary)
                    .flex_none()
                    .relative()
                    .when(!matches!(task, Task::Run | Task::Deep), |line| {
                        line.child(self.ax.text(text.clone(), accesskit::Role::Status))
                    }),
            )
            .child(space());
        if matches!(task, Task::Run | Task::Deep) {
            // Phase-local progress must never masquerade as total batch progress.
            // One deep request may even combine several volumes into a single job.
            let cancelled = !recycling && self.control.cancelled();
            let percent = if cancelled { None } else { p.tracker.percent() };
            let label = if cancelled {
                String::from("等待当前步骤安全结束")
            } else {
                let phase = activity::phase(&p.latest.phase);
                percent.map_or_else(|| phase.to_owned(), |n| format!("{phase}  ·  本阶段 {n}%"))
            };
            let detail = if cancelled {
                None
            } else {
                p.since
                    .and_then(|at| p.tracker.timing(&p.latest, at.elapsed()))
                    .or_else(|| activity::quantities(&p.latest))
            };
            let mut accessible = format!("{text}    {label}");
            if let Some(line) = &detail {
                accessible.push_str("    ");
                accessible.push_str(line);
            }
            content = content
                .child(
                    row()
                        .w_full()
                        .relative()
                        .gap(px(8.))
                        .child(self.ax.text(accessible, accesskit::Role::Label))
                        .child(crate::ui::label(label, t.ink).flex_none())
                        .child(space())
                        .when_some(detail, |r, line| r.child(sub(line, t))),
                )
                .child(activity::meter(
                    &self.ax,
                    "当前阶段进度".into(),
                    percent,
                    t,
                    t.fill,
                ));
            if self.can_stop_after_current() {
                actions = actions.child(self.button(
                    cx,
                    Action::Pause,
                    "",
                    "完成当前项后停止",
                    Kind::Subtle,
                ));
            }
        }
        if self.can_cancel_current() {
            actions = actions.child(self.button(cx, Action::Cancel, "close", "取消", Kind::Danger));
        }
        content.child(actions)
    }

    fn options(&self, edit: Edit, w: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let mut options = col().gap(px(11.));
        let mut actions = row().gap(px(4.));
        if self.mode != Mode::Test {
            if edit == Edit::New {
                options = options.child(
                    row()
                        .gap(px(10.))
                        .child(label("保存到", t.secondary).w(px(56.)))
                        .child(self.field(false, w, cx))
                        .child(self.button(cx, Action::Pick, "folder", "浏览", Kind::Subtle)),
                );
            } else if let Some(report) = &self.report {
                options = options.child(
                    row()
                        .gap(px(9.))
                        .child(icon("folder", 16., t.muted))
                        .child(label(caption(&report.destination), t.secondary)),
                );
            }
            if self.mode == Mode::Deep {
                let label = if self.secret.read(cx).value().is_empty() {
                    "解压选项"
                } else {
                    "已设原包密码"
                };
                actions = actions
                    .child(self.button(
                        cx,
                        Action::Settings(Tab::Options),
                        "key",
                        label,
                        Kind::Subtle,
                    ))
                    .child(self.button(
                        cx,
                        Action::Settings(Tab::Limits),
                        "",
                        "资源上限",
                        Kind::Plain,
                    ));
                if self.drafting() && self.preferred_mode == Mode::Deep && !self.inputs.is_empty() {
                    actions = actions.child(self.button(
                        cx,
                        Action::Browse,
                        "open",
                        "改为打开",
                        Kind::Plain,
                    ));
                }
                if self.deep_form.recycle {
                    actions = actions.child(sub("成功后回收原包", t).text_color(t.red));
                } else if self.policy == Policy::Overwrite {
                    actions = actions.child(sub("将确认替换", t).text_color(t.red));
                }
            } else if edit == Edit::Resume {
                actions = actions.child(label(
                    format!("同名文件  ·  {}", policy_label(self.policy)),
                    t.secondary,
                ));
            } else {
                actions = actions.child(label("同名文件", t.secondary).mr(px(8.)));
                for policy in [
                    Policy::Error,
                    Policy::Rename,
                    Policy::Skip,
                    Policy::Overwrite,
                ] {
                    let kind = if policy == self.policy {
                        Kind::Active
                    } else {
                        Kind::Plain
                    };
                    actions = actions.child(
                        self.button(cx, Action::Policy(policy), "", policy_label(policy), kind)
                            .h(px(29.))
                            .px(px(8.)),
                    );
                }
            }
        } else {
            actions = actions.child(sub("按列表顺序检查，不写入文件。", t));
        }
        actions = actions.child(space());
        if edit != Edit::New {
            actions = actions.child(self.button(cx, Action::Back, "", "返回", Kind::Plain));
        }
        let start = match edit {
            Edit::Resume => "确认继续",
            Edit::Failed | Edit::Skipped => "开始重试",
            Edit::New if self.mode == Mode::Test => "开始检查",
            _ if self.mode == Mode::Deep
                && (self.deep_form.recycle || self.policy == Policy::Overwrite) =>
            {
                "核对计划"
            }
            Edit::New => "开始解压",
        };
        if self.len() != 0 && (!self.blocked || self.mode == Mode::Test) {
            actions = actions.child(self.button(
                cx,
                Action::Start,
                if self.mode == Mode::Test {
                    "shield"
                } else {
                    "extract"
                },
                start,
                Kind::Primary,
            ));
        } else {
            actions = actions.child(
                row()
                    .h(px(32.))
                    .px(px(14.))
                    .rounded(px(7.))
                    .bg(t.hover)
                    .child(label(start, t.muted)),
            );
        }
        options.child(actions)
    }

    fn receipt(&self, r: &Report, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let s = &r.summary;
        let mut result = col().gap(px(9.));
        let mut controls = row().gap(px(5.));
        if let Some(entry) = r.entries.get(self.selected) {
            let detail = if let Some(output) = entry
                .output
                .as_deref()
                .filter(|_| entry.status == Status::Complete && entry.has_output)
            {
                format!("保存到  {output}")
            } else if entry.status == Status::Complete && r.mode == Mode::Test {
                entry.path.clone()
            } else if entry.status == Status::Interrupted && !entry.dest.is_empty() {
                format!("待核对的保存位置  {}", entry.dest)
            } else if !entry.message.is_empty() {
                entry.message.clone()
            } else if !entry.dest.is_empty() {
                format!("{} → {}", entry.path, entry.dest)
            } else {
                entry.path.clone()
            };
            let path = self.details_scroll.wrap(
                "batch-details",
                div()
                    .id("batch-detail")
                    .max_h(px(66.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(t.secondary)
                    .child(self.ax.text(caption(&detail), accesskit::Role::Label))
                    .child(caption(&detail)),
                t,
                cx,
            );
            result = result.child(
                row()
                    .gap(px(8.))
                    .child(div().min_w_0().flex_1().child(path))
                    .when(self.outcome_count() > 0, |line| {
                        line.child(
                            self.button(
                                cx,
                                Action::Outcomes(self.selected),
                                "list",
                                "查看明细",
                                Kind::Subtle,
                            )
                            .flex_none(),
                        )
                    }),
            );
            if entry.recovery.is_some() {
                controls = controls.child(self.button(
                    cx,
                    Action::Open(true),
                    "folder",
                    "恢复目录",
                    Kind::Plain,
                ));
            }
        }
        if s.has_output {
            controls = controls.child(self.button(
                cx,
                Action::Open(false),
                "open",
                "查看输出",
                Kind::Plain,
            ));
        }
        controls = controls.child(space());
        if r.is_saved() || s.pending > 0 {
            controls =
                controls.child(self.button(cx, Action::Discard, "", "放弃批次", Kind::Danger));
            if r.is_saved() {
                controls = controls.child(self.button(
                    cx,
                    Action::Reload,
                    "refresh",
                    "重新读取",
                    Kind::Plain,
                ));
            }
            if s.pending > 0 {
                controls = controls.child(self.button(
                    cx,
                    Action::Edit(Edit::Resume),
                    "forward",
                    &format!("继续 {} 项", s.pending),
                    Kind::Primary,
                ));
            }
        } else {
            let can_retry = s.failed + s.awaiting_review > 0;
            let can_skip = s.retryable_skips > 0;
            controls = controls.child(self.button(
                cx,
                Action::Edit(Edit::New),
                "plus",
                "新批次",
                if can_retry || can_skip {
                    Kind::Plain
                } else {
                    Kind::Primary
                },
            ));
            if can_skip {
                controls = controls.child(self.button(
                    cx,
                    Action::Edit(Edit::Skipped),
                    "",
                    "重试跳过项",
                    Kind::Subtle,
                ));
            }
            if can_retry {
                controls = controls.child(self.button(
                    cx,
                    Action::Edit(Edit::Failed),
                    "refresh",
                    if s.failed == 0 {
                        "重新核对"
                    } else {
                        "重试失败项"
                    },
                    Kind::Primary,
                ));
            }
        }
        result.child(controls)
    }
}

#[cfg(test)]
mod tests {
    use super::{Task, can_cancel};

    #[test]
    fn cancel_actions_follow_the_live_phase_and_task_kind() {
        for task in [Task::Run, Task::Deep, Task::Review] {
            assert!(can_cancel(Some(task), "decoding", false));
            assert!(!can_cancel(Some(task), "recycling", false));
            assert!(!can_cancel(Some(task), "decoding", true));
        }
        for task in [
            None,
            Some(Task::Write),
            Some(Task::Read),
            Some(Task::Dialog),
        ] {
            assert!(!can_cancel(task, "", false));
        }
    }
}
