//! Show both versions together. Long shared destination prefixes belong
//! in the selected detail, where the path can wrap without hiding sizes.
use super::*;
use accesskit::Role;

impl Comparison {
    pub(in crate::app::forms) fn detail(&self) -> String {
        format!(
            "{}   ·   {}\n包内    {}\n已有    {}",
            self.kind, self.target, self.archive, self.existing
        )
    }
}

impl Work {
    pub(in crate::app::forms) fn conflict_row(
        &self,
        f: &Form,
        i: usize,
        item: &Comparison,
        width: f32,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.t;
        let selected = f.selected == Some(i);
        let compact = width < 548.;
        let column = |label: &str, version: &Version| {
            col()
                .flex_none()
                .w(px(158.))
                .child(fixed_text(format!("{label}   {}", version.size()), t.ink))
                .child(sub(version.date.clone(), t))
        };
        let status = || sub(item.kind, t).when(item.blocked, |el| el.text_color(t.red));
        // A GPUI ellipsis on the first pass of a virtual flex column
        // can be cached at zero width. Use the actual font advances.
        let padding = if width < 500. { 32. } else { 48. };
        let reserved = if compact { 112. } else { 2. * (158. + 10.) };
        let available = px((width - padding - 25. - reserved).max(1.));
        let name = || {
            fixed_text(
                file_label::display_name(&item.member, available, w),
                if selected { t.accent } else { t.ink },
            )
        };
        row()
            .id(("report-row", i))
            .relative()
            .h(px(f.table_row_height()))
            .w_full()
            .rounded(px(6.))
            .px(px(9.))
            .pr(px(16.))
            .gap(px(10.))
            .cursor_pointer()
            .when(selected, |el| el.bg(t.tint))
            .when(!selected, |el| el.hover(move |s| s.bg(t.surface)))
            .when(compact, |el| {
                el.child(
                    col()
                        .flex_1()
                        .child(
                            row()
                                .gap(px(6.))
                                .child(name().flex_1())
                                .child(status().flex_none()),
                        )
                        .child(sub(
                            format!(
                                "包内   {}      已有   {}",
                                item.archive.size(),
                                item.existing.size()
                            ),
                            t,
                        )),
                )
            })
            .when(!compact, |el| {
                el.child(col().flex_1().child(name()).child(status()))
                    .child(column("包内", &item.archive))
                    .child(column("已有", &item.existing))
            })
            .child(self.ax.target_in(
                f.id,
                item.member.clone(),
                Action::Inspect(i),
                selected,
                Role::ListBoxOption,
            ))
            .on_click(cx.listener(move |v, _, w, cx| v.act(Action::Inspect(i), w, cx)))
    }
}
