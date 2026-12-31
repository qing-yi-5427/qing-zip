use super::*;

impl BatchWindow {
    pub(super) fn group(&self) -> Option<&DeepReceipt> {
        if self.edit.is_some() {
            return None;
        }
        self.report.as_ref()?.deep.as_deref()
    }

    pub(super) fn group_heading(&self) -> String {
        let Some(g) = self.group() else {
            return String::new();
        };
        let lead = if g.cancelled {
            "已取消"
        } else if g.closed {
            "已结束"
        } else if g.complete() {
            "已完成"
        } else if !g.finished {
            "已暂停"
        } else {
            "部分完成"
        };
        let mut text = format!(
            "{lead}    {} 个压缩包  ·  已保存 {} 个文件  ·  {} 层  ·  累计解码量 {}",
            g.archives,
            g.files,
            g.depth,
            bytes(g.decoded_bytes)
        );
        if !g.closed && !g.pending.is_empty() {
            text.push_str(&format!("  ·  {} 项待处理", g.pending.len()));
        }
        text
    }

    pub(super) fn group_confirm(
        &self,
        body: Div,
        retry: Option<bool>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.t;
        let recycle = self.deep_form.recycle && retry != Some(true);
        let replace = self.policy == Policy::Overwrite;
        let text = match (recycle, replace) {
            (true, true) => "允许替换同名文件。全部成功后仅回收核验通过的单卷原包，分卷保留。",
            (true, false) => {
                "全部成功后仅将核验通过的单卷原包移入回收站。分卷和无法确认的原包会保留。"
            }
            _ => "若包内文件同名，允许替换。各原包使用独立目录，目录重名时另行编号。",
        };
        let mut panel = body.child(
            div()
                .w_full()
                .line_height(px(20.))
                .text_color(t.ink)
                .relative()
                .child(text)
                .child(self.ax.text(text.to_owned(), accesskit::Role::Alert)),
        );
        if let Some(item) = self
            .review
            .as_ref()
            .and_then(|r| r.entries().get(self.selected))
        {
            panel = panel.child(
                div()
                    .id("deep-review")
                    .max_h(px(70.))
                    .overflow_y_scroll()
                    .text_size(px(12.))
                    .text_color(t.secondary)
                    .child(format!(
                        "{}\n目标目录  {}",
                        caption(&item.path),
                        caption(&item.dest)
                    )),
            );
        } else if let Some(group) = self.group()
            && let Some(item) = group.pending.get(self.selected)
        {
            panel = panel.child(sub(caption(&item.source), t));
        }
        let (action, text) = match retry {
            None => (Action::Approve, "确认并开始"),
            Some(true) => (Action::Confirm, "确认并跳过"),
            Some(false) => (Action::Confirm, "确认并继续"),
        };
        panel.child(
            row()
                .gap(px(8.))
                .child(self.button(cx, action, "", text, Kind::ConfirmDelete))
                .child(space())
                .child(self.button(cx, Action::Back, "", "取消", Kind::Subtle)),
        )
    }

    pub(super) fn group_footer(
        &self,
        group: &DeepReceipt,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.t;
        let active = !group.closed && !group.finished;
        let pending = group.pending.get(self.selected).filter(|_| active);
        let mut detail = if let Some(p) = pending {
            let mut text = if p.ancestry.is_empty() {
                caption(&p.source)
            } else {
                caption(&p.ancestry.join("  →  "))
            };
            text.push_str("  ·  ");
            text.push_str(&caption(&p.reason));
            text
        } else {
            group
                .summary
                .lines()
                .map(caption)
                .collect::<Vec<_>>()
                .join("\n")
        };
        if let Some(err) = &group.publish_error
            && !detail.contains(err)
        {
            for line in err.lines() {
                detail.push('\n');
                detail.push_str(&caption(line));
            }
        }
        if group.undiscovered > 0 && pending.is_some() {
            detail.push_str(&format!("\n还有 {} 个文件尚未检查。", group.undiscovered));
        }
        if let Some(path) = &group.recovery {
            detail.push_str(&format!("\n恢复目录  {}", caption(path)));
        }
        let mut panel = col().w_full().gap(px(9.)).child(
            self.details_scroll.wrap(
                "group-details",
                div()
                    .id("group-detail")
                    .relative()
                    .max_h(px(74.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(t.secondary)
                    .child(self.ax.text(detail.clone(), accesskit::Role::Label))
                    .child(detail),
                t,
                cx,
            ),
        );
        if pending.is_some() {
            panel = panel.child(
                row()
                    .gap(px(7.))
                    .child(sub("仅当前成员", t))
                    .child(self.field(true, w, cx))
                    .child(self.button(cx, Action::Vault, "key", "密码本", Kind::Plain)),
            );
        }
        let mut actions = row().gap(px(4.));
        if group.recovery.is_some() {
            actions = actions.child(self.button(
                cx,
                Action::Open(true),
                "folder",
                "恢复目录",
                Kind::Plain,
            ));
        }
        if group.line(self.selected).is_some_and(|l| l.folder) {
            actions = actions.child(self.button(
                cx,
                Action::Open(false),
                "open",
                "查看输出",
                Kind::Plain,
            ));
        }
        if active {
            actions = actions
                .child(self.button(cx, Action::Settings(Tab::Options), "", "选项", Kind::Plain))
                .child(space())
                .child(self.button(cx, Action::DeepEnd, "", "结束会话", Kind::Danger));
            if pending.is_some() {
                actions =
                    actions.child(self.button(cx, Action::DeepSkip, "", "跳过此项", Kind::Subtle));
            }
            if pending.is_some() || group.pending.is_empty() {
                let label = if group.pending.is_empty() && group.publish_error.is_some() {
                    "重新保存"
                } else {
                    "继续"
                };
                actions = actions.child(self.button(
                    cx,
                    Action::DeepContinue,
                    "forward",
                    label,
                    Kind::Primary,
                ));
            } else {
                actions = actions.child(self.button(
                    cx,
                    Action::Select(0),
                    "",
                    "返回待处理项",
                    Kind::Subtle,
                ));
            }
        } else {
            actions = actions.child(space());
            if self.report.as_ref().is_some_and(|r| r.is_saved()) {
                actions =
                    actions.child(self.button(cx, Action::Discard, "", "放弃批次", Kind::Danger));
            } else {
                actions = actions.child(self.button(
                    cx,
                    Action::Edit(Edit::New),
                    "plus",
                    "新批次",
                    Kind::Primary,
                ));
            }
        }
        panel.child(actions)
    }
}
