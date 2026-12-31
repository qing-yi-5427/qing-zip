//! Internal drags only. A drop proposes a copy to the other pane's current
//! directory. It never changes folders, infers a move or writes on release.
use super::*;
use std::cell::OnceCell;
use transfer::Proposal;

struct Dragged {
    owner: EntityId,
    source: usize,
    epochs: [u64; 2],
    proposal: OnceCell<Result<Box<Proposal>, String>>,
}

struct Preview(Palette, String);

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.0;
        row()
            .bg(t.ink)
            .text_color(t.bg)
            .text_size(px(13.))
            .rounded(px(8.))
            .gap(px(8.))
            .px(px(12.))
            .py(px(9.))
            .shadow_md()
            .child(icon("copy", 15., t.bg))
            .child(self.1.clone())
    }
}

impl Files {
    fn can_drag(&self) -> bool {
        !self.busy() && self.menu.is_none() && self.form.is_none()
    }

    pub(super) fn drag_row(
        &self,
        cell: Stateful<Div>,
        source: usize,
        n: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let owner = cx.weak_entity();
        let data = Dragged {
            owner: cx.entity_id(),
            source,
            epochs: self
                .panes
                .each_ref()
                .map(|p| p.epoch.load(Ordering::Acquire)),
            proposal: OnceCell::new(),
        };
        let t = self.t;
        cell.on_drag(data, move |drag, _, w, cx| {
            let plan = drag.proposal.get_or_init(|| {
                owner
                    .update(cx, |view, cx| {
                        if !view.can_drag()
                            || !view
                                .panes
                                .iter()
                                .zip(drag.epochs)
                                .all(|(p, e)| p.matches(e))
                        {
                            return Err("位置已改变，请重新拖动。".into());
                        }
                        let place = view.panes[source].ready()?;
                        if place.item(n).is_none_or(|row| row.linked) {
                            return Err("此项不可传送。".into());
                        }
                        // Retain a multi-selection only when the grabbed row is part of it.
                        if place.selected(n) {
                            view.focus_pane(source, w, cx);
                        } else {
                            view.row_click(source, n, Modifiers::default(), false, w, cx);
                        }
                        view.proposal(false)
                    })
                    .map_err(|_| "来源窗口已关闭。".to_string())?
            });
            let label = match plan {
                Ok(plan) => format!(
                    "复制 {} 项到{}当前目录 · 松开后确认",
                    plan.source.selected_count(),
                    render::side(1 - source)
                ),
                Err(_) => "当前无法复制".into(),
            };
            cx.new(|_| Preview(t, label))
        })
    }

    pub(super) fn drop_list(&self, list: Div, target: usize, cx: &mut Context<Self>) -> Div {
        let owner = cx.entity_id();
        let t = self.t;
        list.can_drop(move |item, _, _| {
            item.downcast_ref::<Dragged>()
                .is_some_and(|d| d.owner == owner && d.source != target)
        })
        .drag_over::<Dragged>(move |style, drag, _, _| {
            if drag.source != target
                && drag.owner == owner
                && matches!(drag.proposal.get(), Some(Ok(_)))
            {
                style.bg(t.tint)
            } else {
                style
            }
        })
        .on_drop(cx.listener(move |v, drag: &Dragged, w, cx| {
            if !v.can_drag() || drag.owner != cx.entity_id() || drag.source == target {
                return;
            }
            let plan = match drag.proposal.get() {
                None => return,
                Some(Err(e)) => return v.error(e.clone(), cx),
                Some(Ok(plan)) => plan,
            };
            if let Err(error) = v.current_transfer(plan.index, plan.epochs, plan.policy) {
                return v.error(error, cx);
            }
            if plan.policy == "overwrite" && plan.target.local().is_some() {
                // As with F5, inspect collisions before presenting replacement counts.
                v.prepare_transfer(plan.clone(), false, w, cx);
            } else {
                v.show(Sheet::Confirm(plan.clone()), vec![], w, cx);
            }
        }))
    }
}
