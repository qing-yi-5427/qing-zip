use super::*;
mod compact;

impl Job {
    fn description(&self) -> String {
        if !self.running()
            && let Some(partial) = &self.progress.partial_output
        {
            return messages::partial_output(partial);
        }
        if let Some(c) = self.creation.as_ref().filter(|c| c.group()) {
            if !self.running() {
                return c.summary();
            }
            let i = c.series.current();
            return format!(
                "第 {} / {} 个    {}",
                i + 1,
                c.series.items.len(),
                caption(leaf(&c.series.items[i].path))
            );
        }
        if !self.error.is_empty() {
            return messages::guidance(&self.error).unwrap_or_else(|| caption(&self.error));
        }
        if let RecoverySource::InnerZip { display, .. } = &self.recovery_source
            && self.output.is_empty()
        {
            return caption(display);
        }
        if !self.running() {
            if !self.output.is_empty() {
                return self.output.clone();
            }
            return self.path.clone();
        }
        self.quantities()
            .or_else(|| activity::current(&self.progress))
            .unwrap_or_else(|| self.path.clone())
    }
    fn outcome(&self) -> String {
        if self.running() {
            return self.headline();
        }
        let seconds = self
            .elapsed
            .unwrap_or_else(|| self.start.elapsed())
            .as_secs_f64();
        let summary = if self.creation.as_ref().is_some_and(|c| c.group()) {
            String::new()
        } else if self.receipt["verified"] == true {
            match self.receipt["archive_bytes"].as_u64() {
                Some(total) => format!("{}    ·    已通过完整性检查", bytes(total)),
                None => "已通过完整性检查".to_owned(),
            }
        } else if let Some(count) = self.receipt["files"].as_u64() {
            let mut text = format!("已写入 {count} 个文件");
            for (key, label) in [("renamed", "改名"), ("skipped", "跳过")] {
                if let Some(n) = self.receipt[key].as_u64().filter(|n| *n > 0) {
                    text.push_str(&format!("    ·    {label} {n}"));
                }
            }
            text
        } else if self.receipt["valid"] == true {
            "完整性检查通过".to_owned()
        } else {
            String::new()
        };
        if summary.is_empty() {
            format!("用时 {seconds:.2} 秒")
        } else {
            format!("{summary}    ·    {seconds:.2} 秒")
        }
    }
    fn color(&self, t: Palette) -> Hsla {
        activity::status(self.status, t).1
    }
    pub(super) fn meter(&self, t: Palette, ax: &Accessibility) -> Div {
        let percent = if self.status == "已完成" {
            Some(100)
        } else if self.running() && !self.cancelling() {
            self.tracker.percent()
        } else {
            None
        };
        activity::meter(
            ax,
            format!("{}  ·  进度", self.label),
            percent,
            t,
            self.color(t),
        )
    }
}

impl Work {
    fn waiting_recovery(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let count = self.pending.waiting();
        (count > 0).then(|| {
            self.plain(
                cx,
                Action::Tool("queued-recovery"),
                "repair",
                format!("核对恢复卷（{count} 组）"),
            )
        })
    }

    pub(crate) fn history(&self, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let mut panel = col().size_full().pt(px(31.)).px(px(34.)).gap(px(15.));
        let clearable = self.jobs.iter().any(|j| !j.retained());
        panel = panel.child(
            row()
                // The clear button first appears when a job terminates. Reserve
                // its full height before that happens, including at 150% DPI.
                .h(px(32.))
                .flex_none()
                .child(title("任务", t))
                .child(space())
                .children(self.waiting_recovery(cx))
                .when(clearable, |e| {
                    e.child(self.plain(cx, Action::ClearJobs, "trash", "清除已结束的记录"))
                }),
        );
        let latest_batch = cx
            .try_global::<qing_zip::batch::window::LatestBatch>()
            .is_some();
        let pending = cx
            .try_global::<qing_zip::batch::window::HistoryProbe>()
            .and_then(|probe| probe.label.clone());
        if latest_batch || pending.is_some() {
            panel = panel.child(
                row().child(
                    self.plain(
                        cx,
                        Action::Tool("latest-batch"),
                        "history",
                        pending
                            .as_deref()
                            .unwrap_or("查看上次批量处理结果")
                            .to_owned(),
                    ),
                ),
            );
        }
        if self.jobs.is_empty() && (latest_batch || pending.is_some() || self.pending.waiting() > 0)
        {
            return panel;
        }
        if self.jobs.is_empty() {
            return panel.child(self.empty(
                "tasks",
                "暂无任务",
                "压缩、解压和校验的进度与结果会显示在这里。",
            ));
        }
        let mut list = col().id("history").flex_1().overflow_y_scroll().pb(px(30.));
        for j in self.jobs.iter().rev() {
            list = list.child(self.job_row(j, cx));
        }
        panel.child(self.jobs_scroll.wrap("history-area", list, t, cx).flex_1())
    }
    pub(crate) fn task_panel(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.t;
        self.ax.scope(u64::MAX - 2);
        let mut list = col()
            .id("short-history")
            .overflow_y_scroll()
            .max_h(px((self.height * 0.55).min(460.)));
        for j in self.jobs.iter().rev().take(8) {
            list = list.child(self.job_row(j, cx));
        }
        div()
            .id("history-back")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, w, cx| {
                    cx.stop_propagation();
                    v.act(Action::Hide, w, cx)
                }),
            )
            .child(
                col()
                    .id("activity")
                    .absolute()
                    .right(px(12.))
                    .bottom(px(40.))
                    .w(px(435.))
                    .p(px(14.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.line)
                    .shadow_lg()
                    .bg(t.bg)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        row()
                            .child(title("最近任务", t).text_size(px(15.)))
                            .child(space())
                            .children(self.waiting_recovery(cx))
                            .child(self.plain(cx, Action::Page(Page::Jobs), "", "查看全部"))
                            .child(self.plain(cx, Action::Hide, "close", "")),
                    )
                    .child(self.activity_scroll.wrap("activity-area", list, t, cx)),
            )
    }
    fn job_row(&self, job: &Job, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let id = job.id;
        let mut line = row()
            .w_full()
            .flex_none()
            // A new rate estimate or a finished neighbour must never move a
            // cancel button under a pointer aimed at a different job.
            .h(px(104.))
            .gap(px(12.))
            .border_b_1()
            .border_color(t.line);
        let (symbol, color) = activity::status(job.status, t);
        let headline = job.headline();
        let state = format!("{}  ·  {headline}", job.label);
        let summary = row()
            .w_full()
            .h(px(18.))
            .gap(px(12.))
            .child(sub(headline, t).text_color(job.color(t)).flex_none())
            .when_some(job.estimate(), |e, text| {
                e.child(space()).child(sub(text, t).truncate())
            });
        line = line
            .relative()
            .child(self.ax.text(state, accesskit::Role::Label))
            .child(icon(symbol, 19., color))
            .child(
                col()
                    .flex_auto()
                    .gap(px(4.))
                    .child(
                        label(job.label.clone(), t.ink)
                            .w_full()
                            .line_height(px(21.))
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(sub(job.description(), t).w_full())
                    .child(if job.running() {
                        job.meter(t, &self.ax)
                    } else {
                        div().flex_none().h(px(5.))
                    })
                    .child(summary),
            );
        if job.running() {
            line = line.child(self.plain(cx, Action::Cancel(id), "", "取消"));
        } else if !job.output.is_empty() {
            line = line.child(self.plain(cx, Action::ShowOutput(id), "folder", ""));
        }
        line.child(self.plain(cx, Action::Task(id), "", "详情"))
    }
}
