//! Read-only view of one archive's retained exceptions. The batch selection,
//! its scroll position and all retry authorizations remain untouched.
use super::*;
use accesskit::Role;

const ROW_HEIGHT: f32 = 56.;

pub(super) struct View {
    cursor: usize,
    count: usize,
    scroll: UniformListScrollHandle,
    viewport: ScrollArea,
    path: ScrollArea,
}

impl View {
    pub(super) fn navigation(&self, key: &str) -> Option<Action> {
        picker::target(Some(self.cursor), self.count, key).map(Action::OutcomeRow)
    }
}

impl BatchWindow {
    fn receipt_rows(&self) -> Option<(&Entry, ExtractionRows<'_>)> {
        if self.task.is_some()
            || self.edit.is_some()
            || self.confirmation.is_some()
            || self.group().is_some()
            || self.vault.is_some()
        {
            return None;
        }
        let entry = self.report.as_ref()?.entries.get(self.selected)?;
        let rows = ExtractionRows::new(entry.outcomes()?);
        (!rows.is_empty()).then_some((entry, rows))
    }

    pub(super) fn outcome_count(&self) -> usize {
        self.receipt_rows().map_or(0, |(_, rows)| rows.len())
    }

    pub(super) fn open_outcomes(&mut self, w: &mut Window) {
        let count = self.outcome_count();
        if count == 0 {
            return;
        }
        self.outcomes = Some(View {
            cursor: 0,
            count,
            scroll: UniformListScrollHandle::new(),
            viewport: ScrollArea::default(),
            path: ScrollArea::default(),
        });
        self.generation = self.generation.wrapping_add(1);
        w.focus(&self.root);
    }

    pub(super) fn outcome_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.outcomes.as_mut() else {
            return;
        };
        match action {
            Action::Back => {
                self.outcomes = None;
                self.generation = self.generation.wrapping_add(1);
                reveal_row(&self.scroll, self.selected, 59.);
            }
            Action::OutcomeRow(i) if i < view.count => {
                view.cursor = i;
                view.path = ScrollArea::default();
                reveal_row(&view.scroll, i, ROW_HEIGHT);
            }
            _ => return,
        }
        w.focus(&self.root);
        cx.notify();
    }

    fn outcome_line(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some((label, path)) = self.receipt_rows().and_then(|(_, rows)| rows.row(i)) else {
            return div().into_any_element();
        };
        let selected = self.outcomes.as_ref().is_some_and(|v| v.cursor == i);
        let t = self.t;
        let action = Action::OutcomeRow(i);
        let name = format!("{label}\n{path}");
        row()
            .id(("batch-outcome", i))
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT))
            .px(px(22.))
            .gap(px(14.))
            .cursor_pointer()
            .when(selected, |s| s.bg(t.tint))
            .when(!selected, |s| s.hover(move |h| h.bg(t.surface)))
            .child(sub((i + 1).to_string(), t).w(px(42.)).flex_none())
            .child(
                col()
                    .flex_1()
                    .gap(px(2.))
                    .child(
                        fixed_text(label, t.ink)
                            .w_full()
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(sub(path.lines().next().unwrap_or_default().to_owned(), t).w_full()),
            )
            .child(
                self.ax
                    .target_as(name, action, selected, Role::ListBoxOption),
            )
            .on_click(cx.listener(move |v, _, w, cx| v.act(action, w, cx)))
            .into_any_element()
    }

    pub(super) fn outcome_page(&self, view: &View, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let back = self.button(cx, Action::Back, "back", "返回批次", Kind::Plain);
        let Some((entry, rows)) = self.receipt_rows() else {
            return col().child(back);
        };
        let title_text = if self.past_report || entry.prior_outcomes {
            "历史解压明细"
        } else {
            "本轮解压明细"
        };
        let heading = format!("{title_text}    {} 项", view.count);
        let source = caption(&entry.path);
        let position = format!("{} / {}", view.cursor + 1, view.count);
        let path = rows
            .row(view.cursor)
            .map(|(_, detail)| detail)
            .unwrap_or_default();
        let list = uniform_list(
            ("batch-outcomes", self.generation),
            view.count,
            cx.processor(|v, range: std::ops::Range<usize>, _, cx| {
                range.map(|i| v.outcome_line(i, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(view.scroll.clone())
        .flex_1()
        .min_h_0()
        .w_full();
        col()
            .flex_1()
            .w_full()
            .child(
                row()
                    .flex_none()
                    .px(px(18.))
                    .h(px(70.))
                    .gap(px(14.))
                    .child(back)
                    .child(
                        col()
                            .flex_1()
                            .relative()
                            .child(title(title_text, t))
                            .child(sub(caption(leaf(&entry.path)), t))
                            .child(self.ax.text(heading, Role::Heading))
                            .child(self.ax.text(source.clone(), Role::Label))
                            .id("batch-outcome-source")
                            .tooltip(move |_, cx| {
                                cx.new(|_| Hint(source.clone().into(), t)).into()
                            }),
                    )
                    .child(
                        label(position.clone(), t.secondary)
                            .flex_none()
                            .relative()
                            .child(self.ax.text(position, Role::Label)),
                    ),
            )
            .child(divider(t))
            .child(
                view.viewport
                    .list("batch-outcomes-viewport", list, view.scroll.clone(), t, cx)
                    .flex_1(),
            )
            .child(divider(t))
            .child(
                col()
                    .flex_none()
                    .w_full()
                    .px(px(22.))
                    .py(px(12.))
                    .bg(t.surface)
                    .child(
                        view.path.wrap(
                            "batch-outcome-path",
                            div()
                                .id("batch-outcome-detail")
                                .max_h(px(92.))
                                .min_h(px(38.))
                                .text_size(px(13.))
                                .line_height(px(19.))
                                .text_color(t.secondary)
                                .child(self.ax.text(path.clone(), Role::Label))
                                .child(path),
                            t,
                            cx,
                        ),
                    ),
            )
    }
}
