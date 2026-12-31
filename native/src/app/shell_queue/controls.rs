//! Controls belong to the current compact receipt. A failed extraction
//! reopens its normal review sheet, including the exact conflict or password
//! flow. A deep session is continued from the original job, never relaunched.
use super::{Command, Hold, Phase, Queue, Update};
use crate::app::{Action, Job, Menu, Work};
use gpui::{prelude::*, *};
use qing_zip::ui::{Kind, row, space, sub};

impl Queue {
    pub(in crate::app) fn waiting_actions(
        &self,
        id: u64,
    ) -> impl Iterator<Item = (&str, Action, Option<Action>)> {
        let current =
            matches!(self.phase, Phase::Running { job, .. } | Phase::Held { job, .. } if job == id);
        self.waiting
            .iter()
            .enumerate()
            .take(if current { self.len() } else { 0 })
            .map(move |(index, request)| {
                (
                    request.path.as_str(),
                    Action::Shell(self.command(id, Update::Remove(index))),
                    (self.approved_defaults.is_none() && request.quick && !request.keep_initial)
                        .then(|| Action::Shell(self.command(id, Update::Preserve(index)))),
                )
            })
    }

    pub(in crate::app) fn preserve_action(&self, id: u64) -> Option<Action> {
        self.can_preserve(id)
            .then(|| Action::Shell(self.command(id, Update::PreserveWaiting)))
    }

    pub(in crate::app) fn clear_action(&self, id: u64) -> Action {
        Action::Shell(self.command(id, Update::Clear))
    }

    pub(in crate::app) fn summary(&self, id: u64) -> Option<String> {
        let count = self.len();
        let message = match self.phase {
            // The worker reports whether cancellation was accepted. The
            // queue only promises to hold the remaining items after a click.
            Phase::Running { job, pause_after } if job == id && count > 0 => {
                if pause_after || self.cancelled == Some(id) {
                    format!("本项后暂停  ·  等待 {count} 项")
                } else {
                    format!("等待 {count} 项")
                }
            }
            Phase::Held {
                job,
                reason: Hold::Session,
            } if job == id && count == 0 => "会话待处理".into(),
            Phase::Held { job, .. } if job == id && count > 0 => {
                format!("队列已暂停  ·  等待 {count} 项")
            }
            Phase::Held {
                job,
                reason: Hold::Failure,
            } if job == id => "队列已暂停".into(),
            _ => return None,
        };
        Some(message)
    }

    pub(in crate::app) fn held(&self, id: u64) -> bool {
        matches!(self.phase,Phase::Held{job,..} if job==id)
    }
}

impl Work {
    pub(in crate::app) fn queue_action(
        &mut self,
        command: Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.shell || self.form.is_some() || self.closing {
            return;
        }
        if !self.shell_queue.apply(command) {
            if matches!(
                command.update,
                Update::PreserveWaiting | Update::Preserve(_)
            ) {
                self.announce("队列已变化，请重新核对等待项。", cx);
            } else if matches!(command.update, Update::Remove(_) | Update::Clear) {
                self.announce("队列已更新，未移出任何等待项。", cx);
            }
            return;
        }
        if command.update == Update::PreserveWaiting {
            self.announce("已为这些等待项保留原包，当前任务不变。", cx);
        } else if matches!(command.update, Update::Preserve(_)) {
            self.announce("该等待项将保留原包，其他任务不变。", cx);
        }
        w.focus(&self.root);
        if self.shell_queue.phase == Phase::Ready {
            self.advance(w, cx);
        }
        cx.notify();
    }

    pub(in crate::app) fn queue_summary(&self, id: u64) -> Option<Div> {
        let text = self.shell_queue.summary(id).or_else(|| {
            let waiting = self.waiting_compressions();
            (waiting > 0).then(|| format!("等待确认 {waiting} 份"))
        })?;
        let accessible = self.ax.text(text.clone(), accesskit::Role::Label);
        Some(row().flex_none().child(sub(text, self.t)).child(accessible))
    }

    pub(in crate::app) fn queue_footer(&self, job: &Job, cx: &mut Context<Self>) -> Option<Div> {
        let q = &self.shell_queue;
        let id = job.id;
        let waiting = !q.is_empty();
        let action = |update| Action::Shell(q.command(id, update));
        let mut footer = row().w_full().gap(px(6.));
        let details = |cx: &mut Context<Self>| self.plain(cx, Action::Task(id), "info", "详情");
        let manage = |cx: &mut Context<Self>| {
            self.plain(cx, Action::Menu(Menu::Waiting(id)), "", "管理队列")
        };
        match q.phase {
            Phase::Running {
                job: current,
                pause_after,
            } if current == id && waiting => {
                footer = footer.child(details(cx)).child(space());
                if q.cancelled != Some(id) {
                    let (change, text) = if pause_after {
                        (Update::KeepGoing, "取消暂停")
                    } else {
                        (Update::PauseAfter, "本项后暂停")
                    };
                    footer = footer.child(self.plain(cx, action(change), "", text));
                }
                footer = footer.child(manage(cx)).child(self.button(
                    cx,
                    Action::Cancel(id),
                    "",
                    "取消",
                    Kind::Subtle,
                ));
            }
            Phase::Held {
                job: current,
                reason,
            } if current == id => {
                let review = if reason == Hold::Failure && job.retry.is_some() {
                    self.button(cx, Action::Task(id), "", "重试设置", Kind::Primary)
                } else if reason == Hold::Session && q.session == Some(id) {
                    self.button(cx, Action::Task(id), "", "处理会话", Kind::Primary)
                } else {
                    details(cx)
                };
                footer = footer.child(review).child(space());
                if waiting {
                    footer = footer.child(manage(cx));
                } else if !job.output.is_empty() {
                    footer = footer.child(self.plain(cx, Action::ShowOutput(id), "", "查看结果"));
                }
                match reason {
                    Hold::Failure => {
                        let label = if waiting {
                            "跳过并继续"
                        } else {
                            "移除此项"
                        };
                        footer = footer.child(self.button(
                            cx,
                            action(Update::Skip),
                            "",
                            label,
                            Kind::Subtle,
                        ));
                    }
                    Hold::Review | Hold::User => {
                        footer = footer.child(self.button(
                            cx,
                            action(Update::Continue),
                            "",
                            "继续队列",
                            Kind::Primary,
                        ));
                    }
                    Hold::Session => {
                        if let Some(source) = q.session.filter(|source| *source != id) {
                            footer = footer.child(self.button(
                                cx,
                                Action::Task(source),
                                "",
                                "继续会话",
                                Kind::Primary,
                            ));
                        }
                    }
                }
                footer = footer.child(self.plain(cx, Action::Exit, "", "关闭"));
            }
            _ => return None,
        }
        Some(footer)
    }
}
