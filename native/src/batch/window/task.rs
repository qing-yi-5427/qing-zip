use super::*;
use crate::batch::plan::DeepDraftIssue;
use async_channel::Sender;

pub(super) enum Outcome {
    Loaded(Recovery),
    Prepared(Box<Reviewed>),
    DraftIssue(DeepDraftIssue),
    Report(Report),
    Discarded(Report),
    Inputs(Vec<String>),
    Destination(String),
    RecoveryFolder(String),
    Revealed(bool),
    Vault(picker::Picker),
    Password(String),
    Notice(String),
    Backup(String),
}

pub(super) enum Message {
    Reviewing(usize, usize),
    Activity(Event),
    Done(Result<Outcome, String>),
}

impl BatchWindow {
    pub(super) fn launch(
        &mut self,
        task: Task,
        w: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Control, &Sender<Message>) -> Result<Outcome, String> + Send + 'static,
    ) {
        if self.task.is_some() {
            return;
        }
        self.task = Some(task);
        self.generation = self.generation.wrapping_add(1);
        self.notice.clear();
        self.control = Control::default();
        let ctl = self.control.clone();
        let (tx, rx) = async_channel::bounded(48);
        cx.background_executor()
            .spawn(async move {
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&ctl, &tx)))
                        .unwrap_or_else(|_| {
                            Err("批量操作意外中断，请重新读取记录并核对输出目录。".into())
                        });
                let _ = tx.send_blocking(Message::Done(result));
            })
            .detach();
        cx.spawn_in(w, async move |this, cx| {
            while let Ok(message) = rx.recv().await {
                if this
                    .update_in(cx, |v, w, cx| {
                        v.receive(message, w, cx);
                        for _ in 0..47 {
                            let Ok(m) = rx.try_recv() else { break };
                            v.receive(m, w, cx);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn reload(&mut self, w: &Window, cx: &mut Context<Self>) {
        self.launch(Task::Read, w, cx, |_, _| {
            super::super::load().map(Outcome::Loaded)
        });
    }

    pub(super) fn prepare(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(edit) = self.edit else { return };
        if self.mode == Mode::Deep && self.deep_form.recycle && crate::preferences::isolated() {
            self.notice = "隔离运行时不回收原包。请在解压选项中关闭回收。".into();
            return;
        }
        let inputs = self.inputs.clone();
        let dest = self.destination.read(cx).value().to_owned();
        let mode = self.mode;
        let policy = self.policy;
        let deep = if mode == Mode::Deep {
            match self.deep_form.read(policy, cx) {
                Ok(opts) => Some((opts, self.secret.read(cx).value().to_owned())),
                Err(e) => {
                    self.notice = e;
                    self.deep_form.tab = Some(Tab::Limits);
                    return;
                }
            }
        } else {
            None
        };
        let origin = self.report.clone();
        let passwords = std::mem::take(&mut self.passwords);
        self.progress = ProgressView::default();
        self.launch(Task::Review, w, cx, move |ctl, tx| {
            let prior = || origin.as_deref().ok_or("请重新查看批量结果。");
            let mut plan = match edit {
                Edit::New => Plan::new(Arc::unwrap_or_clone(inputs), dest, mode, policy)?,
                Edit::Resume => prior()?.resume()?,
                Edit::Failed => prior()?.retry_failed()?,
                Edit::Skipped => prior()?.retry_skipped()?,
            };
            plan.set_policy(policy)?;
            if let Some((opts, password)) = deep {
                plan.set_deep_options(opts)?;
                if let Some(issue) = plan.check_deep_draft(ctl)? {
                    return Ok(Outcome::DraftIssue(issue));
                }
                plan.set_deep_password(password)?;
            }
            for (index, password) in passwords {
                plan.set_password(index, password)?;
            }
            let reviewed = plan.review_with_progress(ctl, |done, total| {
                if tx.send_blocking(Message::Reviewing(done, total)).is_err() {
                    ctl.cancel()
                }
            })?;
            Ok(Outcome::Prepared(Box::new(reviewed)))
        });
    }

    pub(super) fn run(
        &mut self,
        reviewed: Reviewed,
        approved: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        self.progress = ProgressView {
            total: if self.mode == Mode::Deep {
                1
            } else {
                reviewed.plan.report.summary.pending
            },
            ..Default::default()
        };
        self.secret.update(cx, |field, c| field.set("", c));
        self.launch(Task::Run, w, cx, move |ctl, tx| {
            reviewed
                .run(approved, ctl, |event| {
                    if tx.send_blocking(Message::Activity(event)).is_err() {
                        ctl.cancel()
                    }
                })
                .map(Outcome::Report)
        });
    }

    pub(super) fn deep(
        &mut self,
        action: DeepAction,
        confirmed: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(report) = self.report.clone() else {
            return;
        };
        let Some(group) = report.deep.as_deref() else {
            return;
        };
        let node = group.pending.get(self.selected).map(|p| p.node);
        let skip = matches!(action, DeepAction::Skip);
        let options = if matches!(action, DeepAction::End) {
            None
        } else {
            if !group.pending.is_empty() && node.is_none() {
                self.notice = "请先选择要处理的成员。".into();
                return;
            }
            if !confirmed
                && (self.policy == Policy::Overwrite
                    || (!skip && self.deep_form.recycle && group.recycle_pending))
            {
                self.confirmation = Some(Confirmation::Continue(skip));
                return;
            }
            match self.deep_form.read(self.policy, cx) {
                Ok(opts) => Some(opts),
                Err(e) => {
                    self.notice = e;
                    self.deep_form.tab = Some(Tab::Limits);
                    return;
                }
            }
        };
        let attempt = DeepAttempt {
            action,
            node,
            policy: self.policy,
            options,
            confirmed,
        };
        self.progress = ProgressView {
            total: 1,
            ..Default::default()
        };
        self.secret.update(cx, |field, c| field.set("", c));
        self.launch(Task::Deep, w, cx, move |ctl, tx| {
            let mut report = Arc::unwrap_or_clone(report);
            report.continue_deep_at(attempt, ctl, |event| {
                if tx.send_blocking(Message::Activity(event)).is_err() {
                    ctl.cancel()
                }
            })?;
            Ok(Outcome::Report(report))
        });
    }

    fn completed(&mut self, report: Report, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(receipt) = &report.deep
            && !receipt.recycled.is_empty()
        {
            cx.set_global(Recycled(receipt.recycled.clone()));
        }
        let complete = report
            .deep
            .as_ref()
            .is_some_and(|r| r.complete() && r.password_error.is_none())
            && report.warnings.is_empty();
        self.show_report(report, w, cx);
        if !complete {
            return;
        }
        self.deep_form.save(self.policy, cx);
        let close = self.deep_form.close_after;
        if self.deep_form.open_after
            && !crate::preferences::isolated()
            && let Some(group) = self.group()
            && !group.outputs.is_empty()
        {
            let path = if group.outputs.len() == 1 {
                group.outputs[0].clone()
            } else {
                common_folder(&group.outputs).unwrap_or_else(|| group.outputs[0].clone())
            };
            self.launch(Task::Dialog, w, cx, move |_, _| {
                qing_desktop::desktop::reveal_path(path)?;
                Ok(Outcome::Revealed(close))
            });
        } else if close {
            w.remove_window();
        }
    }

    fn receive(&mut self, message: Message, w: &mut Window, cx: &mut Context<Self>) {
        match message {
            Message::Reviewing(i, n) => {
                self.progress.text = if self.mode == Mode::Deep {
                    format!("核对原包  {i} / {n}")
                } else {
                    format!("核对同名文件  {i} / {n}")
                }
            }
            Message::Activity(event) => self.advance(event),
            Message::Done(result) => {
                if matches!(self.task, Some(Task::Run | Task::Deep | Task::Write)) {
                    HistoryProbe::changed(cx);
                }
                if result.is_err() && self.task == Some(Task::Read) {
                    self.blocked = true;
                }
                self.task = None;
                self.progress = ProgressView::default();
                match result {
                    Ok(outcome) => self.apply(outcome, w, cx),
                    Err(error) => self.notice = error,
                }
            }
        }
    }

    fn advance(&mut self, event: Event) {
        match event {
            Event::Started { index, path, .. } => {
                self.progress.current = Some(index);
                self.progress.text = leaf(&path).into();
                self.progress.since = Some(std::time::Instant::now());
                self.progress.latest = Default::default();
                self.progress.tracker = Default::default();
                self.selected = index;
                self.scroll.scroll_to_item(index, ScrollStrategy::Center);
            }
            Event::Progress {
                index, progress, ..
            } => {
                let p = &mut self.progress;
                if p.current != Some(index) {
                    return;
                }
                let elapsed = p.since.map(|at| at.elapsed()).unwrap_or_default();
                p.tracker.observe(&p.latest, &progress, index, elapsed);
                p.latest = progress;
            }
            Event::Finished { index, entry } => {
                self.progress.completed = (self.progress.completed + 1).min(self.progress.total);
                self.progress.current = None;
                self.progress.since = None;
                self.progress.text.clear();
                self.progress.tracker = Default::default();
                self.progress.latest = Default::default();
                self.progress.outcomes.insert(index, entry);
            }
            Event::Warning(warning) => self.notice = warning,
        }
    }

    fn apply(&mut self, outcome: Outcome, w: &mut Window, cx: &mut Context<Self>) {
        match outcome {
            Outcome::Loaded(result) => {
                self.blocked = matches!(result, Recovery::Unsupported | Recovery::Damaged);
                self.damaged = matches!(result, Recovery::Damaged);
                match result {
                    Recovery::Ready(r) => self.show_report(*r, w, cx),
                    Recovery::Damaged => {
                        self.notice = "续跑记录不完整。请先备份记录，再开始新的解压批次。".into()
                    }
                    Recovery::Unsupported => {
                        self.notice = "无法识别此版本的续跑记录，已保留原文件。".into()
                    }
                    Recovery::Empty if self.show_previous => self.previous(w, cx),
                    Recovery::Empty => self.new_draft(w, cx),
                }
            }
            Outcome::DraftIssue(issue) => {
                if self.control.stopping() {
                    return;
                }
                let (i, message) = match issue {
                    DeepDraftIssue::RootCount(message) => (1, message),
                    DeepDraftIssue::Recovery(message) => (5, message),
                };
                self.notice = message;
                self.deep_form.tab = Some(Tab::Limits);
                self.deep_form.fields[i].update(cx, |f, c| f.focus(w, c, true));
            }
            Outcome::Prepared(reviewed) => {
                let reviewed = *reviewed;
                if self.control.stopping() {
                    return;
                }
                if !reviewed.needs_confirmation() {
                    self.run(reviewed, false, w, cx)
                } else {
                    self.scroll = UniformListScrollHandle::new();
                    self.selected = 0;
                    self.review = Some(reviewed);
                    w.focus(&self.root);
                }
            }
            Outcome::Discarded(report) => self.show_report(report, w, cx),
            Outcome::Report(report) => self.completed(report, w, cx),
            Outcome::Revealed(close) => {
                if close {
                    w.remove_window();
                }
            }
            Outcome::RecoveryFolder(value) => {
                if !value.is_empty() {
                    self.deep_form.fields[5].update(cx, |f, c| f.set(value, c));
                }
            }
            Outcome::Inputs(inputs) => self.add(inputs, cx),
            Outcome::Destination(value) => {
                if !value.is_empty() {
                    self.destination.update(cx, |f, c| f.set(value, c));
                }
            }
            Outcome::Vault(picker) => {
                if picker.len() == 0 {
                    self.notice = "密码本中还没有保存的密码。".into();
                } else {
                    self.vault = Some(picker);
                    self.scroll = UniformListScrollHandle::new();
                    w.focus(&self.root);
                }
            }
            Outcome::Password(value) => {
                self.vault = None;
                self.scroll
                    .scroll_to_item(self.selected, ScrollStrategy::Center);
                self.secret.update(cx, |f, c| {
                    f.set(value, c);
                    f.focus(w, c, false);
                });
            }
            Outcome::Backup(value) => {
                self.damaged = false;
                self.blocked = false;
                self.notice = format!("损坏记录已备份到 {value}");
            }
            Outcome::Notice(value) => self.notice = value,
        }
    }
}
