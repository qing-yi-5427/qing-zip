//! Highlighting a row is independent of checking it for a recycle review.
use super::*;
use accesskit::Role;
use qing_zip::batch::holds::RecoveryList;

impl Work {
    pub(in crate::app) fn mark_recovery(
        &mut self,
        sheet: u64,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(f) = self
            .form
            .as_mut()
            .filter(|f| f.id == sheet && !f.busy && !f.writing)
        else {
            return Ok(());
        };
        let Some(list) = f.recovery.as_mut() else {
            return Ok(());
        };
        list.toggle(index)?;
        f.selected = Some(index);
        f.sync_recovery_actions();
        f.edited();
        cx.notify();
        Ok(())
    }

    pub(in crate::app::forms) fn recovery_row(
        &self,
        f: &Form,
        items: &RecoveryList,
        i: usize,
        name: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.t;
        let selected = f.selected == Some(i);
        let scope = f.id;
        let eligible = items.rows().get(i).is_some_and(|item| item.can_recycle);
        let on = items.checked(i);
        let mut item = row()
            .id(("recovery-row", i))
            .relative()
            .h(px(46.))
            .w_full()
            .rounded(px(6.))
            .px(px(6.))
            .gap(px(5.))
            .cursor_pointer()
            .when(selected, |e| e.bg(t.tint))
            .when(!selected, |e| e.hover(move |s| s.bg(t.surface)));
        if eligible {
            let toggle = div()
                .id(("recovery-check", i))
                .relative()
                .flex_none()
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .focus(move |s| s.bg(t.surface))
                .child(checkbox(t, on))
                .when(self.scope_active(scope), |control| {
                    self.ax.control(
                        control,
                        format!("勾选 {value}"),
                        Action::MarkRecovery(scope, i),
                        on,
                        Role::CheckBox,
                        cx,
                    )
                })
                .on_click(pointer_click(cx, move |v, _, w, cx| {
                    cx.stop_propagation();
                    v.act(Action::MarkRecovery(scope, i), w, cx);
                }))
                .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                        cx.stop_propagation();
                        w.prevent_default();
                        if !e.is_held && !e.keystroke.modifiers.modified() {
                            v.act(Action::MarkRecovery(scope, i), w, cx);
                        }
                    }
                }));
            item = item.child(toggle);
        } else {
            item = item.child(
                div()
                    .w(px(28.))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .child(icon("folder", 16., t.muted)),
            );
        }
        item.child(
            col()
                .flex_auto()
                .min_w_0()
                .gap(px(1.))
                .child(
                    fixed_text(name.to_owned(), if selected { t.accent } else { t.ink }).w_full(),
                )
                .child(sub(value.to_owned(), t).w_full()),
        )
        .child(self.ax.target_in(
            f.id,
            format!("{name}    {value}"),
            Action::Inspect(i),
            selected,
            Role::ListBoxOption,
        ))
        .on_click(cx.listener(move |v, _, w, cx| v.act(Action::Inspect(i), w, cx)))
    }
}
