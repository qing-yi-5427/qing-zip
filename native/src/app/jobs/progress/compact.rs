//! Explorer progress keeps user-sized and snapped bounds. On taller
//! windows group the task and its controls in a single readable column.
use super::*;

impl Work {
    fn task_art(&self, job: &Job, cx: &App) -> Div {
        let created = job.operation == "create";
        let t = self.t;
        let (symbol, color) = activity::status(job.status, t);
        let size = if self.height >= 530. { 82. } else { 64. };
        let mut glyph = div()
            .relative()
            .size(px(size))
            .child(file_icon(&job.path, !created, size, t, cx));
        if !job.running() {
            glyph = glyph.child(
                row()
                    .absolute()
                    .bottom(px(0.))
                    .right(px(-13.))
                    .size(px(30.))
                    .justify_center()
                    .rounded_full()
                    .bg(t.bg)
                    .child(icon(symbol, 25., color)),
            );
        }
        row().w_full().justify_center().mb(px(12.)).child(glyph)
    }

    pub(crate) fn compact(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let area = col().flex_1().w_full().items_center().justify_center();
        if self.form.is_some() {
            return area;
        }
        let Some(job) = self.recent_job() else {
            return area.child(sub("正在准备…", t));
        };
        let id = job.id;
        let roomy = self.height >= 424.;
        let stretch = self.height < 314.;
        let width = (self.width - 44.).clamp(1., 586.);
        let text = job.description();
        let is_path = !text.is_empty() && (text == job.path || text == job.output);
        let group_result = !job.running() && job.creation.as_ref().is_some_and(|c| c.group());
        let full: SharedString = if is_path {
            caption(&text).into()
        } else {
            text.into()
        };
        let shown = if is_path {
            display_path(full.clone(), px(width - 4.), w)
        } else {
            full.clone()
        };
        let trimmed = shown != full;
        let pct = if job.running() {
            job.short_status()
        } else {
            job.status.to_owned()
        };
        let title_size = if roomy { 19. } else { 16. };
        // Reserve the status and both gaps including the inline glyph at small heights.
        let reserved = pct.chars().count() as f32 * 14. + if roomy { 15. } else { 48. };
        let heading = file_label::heading(&job.label, px(width - reserved), title_size, w);
        let panel = col()
            .w(px(width))
            .gap(px(if roomy { 12. } else { 8. }))
            .when(stretch, |p| p.flex_1().py(px(17.)))
            .when(!stretch, |p| p.flex_none())
            .when(roomy, |p| p.child(self.task_art(job, cx)))
            .child(
                row()
                    .gap(px(12.))
                    .w_full()
                    .when(!roomy, |header| {
                        header.child(icon(
                            if job.operation == "create" {
                                "create"
                            } else {
                                "extract"
                            },
                            21.,
                            t.accent,
                        ))
                    })
                    .child(
                        fixed_text(heading, t.ink)
                            .text_size(px(title_size))
                            .line_height(px(30.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex_1()
                            .relative()
                            .child(self.ax.text(job.label.clone(), accesskit::Role::Heading)),
                    )
                    .child(
                        label(pct.clone(), job.color(t))
                            .relative()
                            .child(self.ax.text(pct, accesskit::Role::Status))
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
            .child(
                label(shown, t.secondary)
                    .id("compact-description")
                    .text_size(px(13.))
                    .w_full()
                    .when(is_path || group_result, |line| {
                        line.relative()
                            .child(self.ax.text(full.to_string(), accesskit::Role::Label))
                    })
                    .when(trimmed || group_result, |line| {
                        line.tooltip(move |_, cx| cx.new(|_| actions::Hint(full.clone(), t)).into())
                    }),
            )
            .when(job.running() || job.status == "已完成", |pane| {
                pane.child(job.meter(t, &self.ax).mt(px(5.)))
            })
            .when_some(job.estimate(), |e, text| e.child(sub(text, t)))
            .child(
                row()
                    .child({
                        let summary = job.outcome();
                        sub(summary.clone(), t)
                            .relative()
                            .child(self.ax.text(summary, accesskit::Role::Label))
                    })
                    .child(space())
                    .when_some(self.queue_summary(id), |e, summary| e.child(summary)),
            )
            .when(stretch, |p| p.child(space()))
            .when(!stretch, |p| p.child(divider(t).mt(px(14.)).mb(px(3.))));
        if let Some(footer) = self.queue_footer(job, cx) {
            return area.child(panel.child(footer));
        }
        let mut footer = row()
            .gap(px(8.))
            .child(self.plain(cx, Action::Task(id), "info", "详情"))
            .when(
                job.operation == "create" && self.jobs.len() > 1 && width >= 375.,
                |footer| footer.child(self.plain(cx, Action::CompressionReceipts, "", "最近结果")),
            )
            .child(space());
        if job.running() {
            footer = footer.child(self.button(cx, Action::Cancel(id), "", "取消", Kind::Subtle));
        } else {
            if !job.output.is_empty() {
                footer = footer.child(self.plain(cx, Action::ShowOutput(id), "folder", "查看结果"));
            }
            footer = if job.operation == "create" && self.waiting_compressions() > 0 {
                footer.child(self.button(
                    cx,
                    Action::NextCompression(id),
                    "",
                    "继续下一份",
                    Kind::Primary,
                ))
            } else {
                footer.child(self.button(cx, Action::Exit, "", "关闭", Kind::Primary))
            };
        }
        area.child(panel.child(footer))
    }
}
