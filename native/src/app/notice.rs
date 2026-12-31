//! A modal confirmation is public only inside the sheet that initiated it.
//! Background work can finish with an unrelated dialog in the foreground.
use super::*;
use std::borrow::Cow;

pub(super) const READ_ONLY: &str = "未能载入设置。已使用默认值，本次更改不会保存。";

pub(super) struct Notice {
    id: u64,
    text: Cow<'static, str>,
    owner: Owner,
}

#[derive(Clone, Copy, PartialEq)]
enum Owner {
    Workbench,
    Form(u64),
    Job(u64),
}

impl Notice {
    fn expired(&self, active_form: Option<u64>, showing: impl FnOnce(u64) -> bool) -> bool {
        match self.owner {
            Owner::Workbench => false,
            Owner::Form(id) => Some(id) != active_form,
            // The receipt itself presents the status. Do not cover its
            // controls or dismiss another task's completion by label.
            Owner::Job(id) => showing(id),
        }
    }

    fn live_label(&self, active_form: Option<u64>, obscured: bool) -> Option<&'static str> {
        // Never expose dynamic text (which may include paths or diagnostics)
        // through the live region of this or any other accessibility scope.
        let scope = active_form.map_or(Owner::Workbench, Owner::Form);
        match self.text {
            Cow::Borrowed(label) if self.owner == scope && !obscured => Some(label),
            _ => None,
        }
    }
}

impl Work {
    pub(super) fn notify(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.notice(Cow::Owned(text.into()), Owner::Workbench, cx)
    }

    pub(super) fn notify_job(&mut self, job: u64, text: String, cx: &mut Context<Self>) {
        self.notice(Cow::Owned(text), Owner::Job(job), cx)
    }

    pub(super) fn announce(&mut self, label: &'static str, cx: &mut Context<Self>) {
        self.notice(Cow::Borrowed(label), Owner::Workbench, cx)
    }

    pub(super) fn announce_form(&mut self, label: &'static str, cx: &mut Context<Self>) {
        if let Some(form) = &self.form {
            self.notice(Cow::Borrowed(label), Owner::Form(form.id), cx);
        }
    }

    fn notice(&mut self, text: Cow<'static, str>, owner: Owner, cx: &mut Context<Self>) {
        // next_id also guards the interaction that requested a result sheet.
        // A background completion can show a notice without changing focus.
        self.notice_sequence = self.notice_sequence.wrapping_add(1);
        let id = self.notice_sequence;
        self.toast = Some(Notice { id, text, owner });
        cx.notify();
        cx.spawn(async move |this, cx| {
            Timer::after(Duration::from_millis(4500)).await;
            let _ = this.update(cx, |v, cx| v.dismiss_notice(id, cx));
        })
        .detach();
    }

    /// A new attempt replaces the previous success on this sheet only.
    pub(super) fn clear_form_notice(&mut self, form: u64) {
        if self
            .toast
            .as_ref()
            .is_some_and(|old| old.owner == Owner::Form(form))
        {
            self.toast = None;
        }
    }

    fn dismiss_notice(&mut self, id: u64, cx: &mut Context<Self>) {
        // A timer or click from the previous notice cannot hide its successor.
        if self.toast.as_ref().is_some_and(|current| current.id == id) {
            self.toast = None;
            cx.notify();
        }
    }

    pub(super) fn draw_notice(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let notice = self.toast.as_ref()?;
        let owner = self.form.as_ref().map(|form| form.id);
        // Once Settings shows the persistent explanation, stop covering
        // controls with the startup toast. Leave unrelated notices alone.
        if notice.expired(owner, |id| {
            self.form.as_ref().is_some_and(|f| f.displays_job(id))
        }) || (self.page == Page::Settings && matches!(notice.text, Cow::Borrowed(READ_ONLY)))
        {
            self.toast = None;
            return None;
        }
        let t = self.t;
        let id = notice.id;
        // Menus, task panels and a sheet blocked by a pending write all
        // install their own accessibility scope during this render pass.
        let obscured = self.ax.current_scope() != owner.unwrap_or(0);
        let live = notice.live_label(owner, obscured);
        // The left side of a destructive footer is intentionally empty.
        // Centering a confirmation here can intercept the Cancel button.
        let guarded = matches!(notice.owner, Owner::Form(_)) && self.destructive_dialog();
        let beside = guarded && self.width >= 620.;
        let bottom = if guarded && !beside {
            90.
        } else if self.shell {
            10.
        } else {
            46.
        };
        Some(
            row()
                .absolute()
                .bottom(px(bottom))
                .left(px(20.))
                .right(px(20.))
                .when(beside, |e| e.left(px((self.width - 540.) / 2.)))
                .when(!beside, |e| e.justify_center())
                .child(
                    row()
                        .id("notice")
                        .relative()
                        .when_some(live, |e, label| {
                            e.child(self.ax.text(label.into(), accesskit::Role::Status))
                        })
                        .on_click(cx.listener(move |v, _, _, cx| v.dismiss_notice(id, cx)))
                        .max_w(px(if beside { 240. } else { 710. }))
                        .px(px(16.))
                        .py(px(10.))
                        .gap(px(10.))
                        .bg(t.ink)
                        .text_color(t.bg)
                        .rounded(px(9.))
                        .shadow_md()
                        .child(div().flex_shrink().child(notice.text.to_string()))
                        .child(icon("close", 14., t.bg)),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Cow, Notice, Owner};

    #[test]
    fn opening_a_receipt_consumes_only_its_own_completion() {
        let notice = Notice {
            id: 8,
            text: Cow::Owned("已完成".into()),
            owner: Owner::Job(11),
        };
        assert!(!notice.expired(None, |_| false));
        assert!(!notice.expired(Some(11), |job| job == 12));
        assert!(notice.expired(Some(17), |job| job == 11));
        assert!(notice.live_label(None, false).is_none());
    }

    #[test]
    fn confirmations_stay_in_their_original_accessibility_scope() {
        let mut notice = Notice {
            id: 1,
            text: Cow::Borrowed("已复制诊断"),
            owner: Owner::Form(7),
        };
        assert_eq!(notice.live_label(Some(7), false), Some("已复制诊断"));
        assert!(!notice.expired(Some(7), |_| true));
        assert!(notice.live_label(Some(7), true).is_none());
        for unrelated in [Some(6), Some(8), None] {
            assert!(notice.live_label(unrelated, false).is_none());
            assert!(notice.expired(unrelated, |_| false));
        }
        notice.owner = Owner::Workbench;
        assert!(notice.live_label(Some(7), false).is_none());
        assert!(notice.live_label(None, true).is_none());
        assert!(notice.live_label(None, false).is_some());
        notice.text = Cow::Owned("dynamic diagnostic".into());
        assert!(notice.live_label(None, false).is_none());
        notice.owner = Owner::Form(7);
        assert!(notice.live_label(Some(7), false).is_none());
    }
}
