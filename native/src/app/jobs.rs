use super::*;
use std::time::Instant;
mod admission;
mod closing;
pub(super) use closing::CloseGroup;
mod copy;
mod deep;
mod defaults;
pub(super) use admission::Submission;
pub(super) use defaults::Destination;
mod live;
mod manifest;
pub(super) use manifest::Manifest;
mod presentation;
mod progress;
pub(super) use presentation::CancelledReview;
use presentation::Origin;
mod retry;
use dispatch::{Control, Event, Failure};
use shell_queue::Outcome as QueueOutcome;

#[derive(Clone, Default)]
pub(super) struct Opening {
    pub queued: Option<navigation::Choice>,
    pub refresh: Option<(u64, u64)>,
    pub password: Option<String>,
    pub codepage: Option<u32>,
    pub nested: Option<(u64, String)>,
}

#[derive(Clone)]
pub(super) enum Intent {
    Browse(Opening),
    Extract {
        open: bool,
        close: bool,
    },
    Create(Arc<forms::Creation>),
    Mutate,
    Add {
        tab: u64,
        protected: bool,
    },
    Nested,
    Saved,
    External,
    Clipboard {
        files: Arc<desktop::desktop::ClipboardSelection>,
        generation: clipboard::Generation,
    },
    Drag(String),
    Details,
    InnerRepair {
        session: u64,
        display: Arc<str>,
    },
    Recheck(u64),
    Normal,
    Comment(navigation::Target),
    Repack,
    Checksums(String),
}
/// A task may outlive its originating tab. Retain a small immutable
/// summary, never a browser, a selection, or credentials.
pub(super) struct PropertyOverview {
    pub nested_name: Option<String>,
    pub summary: qing_model::Summary,
}

/// History must never turn an editor's private file into an ordinary input.
pub(super) enum RecoverySource {
    Archive,
    Blocked,
    InnerZip { session: u64, display: Arc<str> },
}

pub(super) struct Job {
    pub id: u64,
    pub properties: Option<Box<PropertyOverview>>,
    pub label: String,
    // The unqualified title is retained only for same-name extractions.
    base_label: Option<String>,
    pub path: String,
    pub operation: String,
    pub progress: Progress,
    tracker: activity::Tracker,
    origin: Option<Origin>,
    // Spans both stages of a nested open. A second user request may
    // join an in-flight listing and claim its result before it arrives.
    open_choice: Option<navigation::Choice>,
    // Bound to the tab and revision that this listing can actually replace.
    refreshing: Option<(u64, u64)>,
    pub from_tool_search: bool,
    pub recovery_source: RecoverySource,
    pub repack: bool,
    /// A later test at an output path is not the original write verification.
    /// This link is navigational; it never upgrades the creation receipt.
    pub rechecks: Option<u64>,
    visible_second: u64,
    pub status: &'static str,
    pub output: String,
    pub receipt: Arc<Value>,
    pub manifest: Option<Arc<Manifest>>,
    pub error: String,
    pub compare: String,
    pub retry: Option<(Ticket, Intent)>,
    pub deep: Option<Box<deep::Deep>>,
    /// A retry draft has neither a credential nor a book ID. Keep only the
    /// distinction between an initial prompt and a failed supplied input.
    pub supplied_password: bool,
    pub creation: Option<Arc<forms::Creation>>,
    expected_recycle: bool,
    defaults: Option<Box<defaults::Choice>>,
    control: Option<Control>,
    start: Instant,
    elapsed: Option<Duration>,
}
impl Work {
    pub(super) fn refreshing_directory(&self, tab: &Tab) -> bool {
        tab.stale
            && self.jobs.iter().rev().any(|job| {
                job.running()
                    && job
                        .refreshing
                        .is_some_and(|(id, epoch)| tab.matches_listing(id, epoch, &job.path))
            })
    }
}

impl Job {
    pub fn running(&self) -> bool {
        self.control.is_some()
    }
    pub fn issue(&self) -> bool {
        self.active_session().is_some()
            || matches!(self.status, "失败" | "需处理" | "部分完成")
            || self.progress.partial_output.is_some()
            || (self.status == "已取消" && !self.output.is_empty())
    }
    pub fn headline(&self) -> String {
        let elapsed = self.elapsed.unwrap_or_else(|| self.start.elapsed());
        if !self.running() {
            return format!("{}  ·  {:.2} 秒", self.status, elapsed.as_secs_f64());
        }
        let phase = if self.cancelling() {
            "正在取消"
        } else {
            activity::phase(&self.progress.phase)
        };
        let seconds = elapsed.as_secs();
        let time = if seconds < 60 {
            format!("{seconds} 秒")
        } else {
            format!("{} 分 {:02} 秒", seconds / 60, seconds % 60)
        };
        format!("{phase}  ·  已用 {time}")
    }
    pub fn cancel(&self) -> Result<(), String> {
        if let Some(c) = &self.control {
            c.cancel()?;
        }
        Ok(())
    }
}
fn job_name(r: &Request, shell: bool) -> String {
    let action = match r.operation.as_str() {
        "list" => "打开",
        "test" => "检查完整性",
        "create" => "创建压缩包",
        "extract" if r.require_new_folder => "重新打包前解压",
        "extract" if r.smart => "智能解压",
        "extract" => "解压",
        "deep-extract" if shell => "一键解压",
        "deep-extract" => "深度解压",
        "deep-resume" => "继续解压",
        "deep-discard" => "结束解压",
        "delete" => "删除包内条目",
        "add" => "添加文件",
        "rename" => "重命名",
        "comment-set" => "更新注释",
        "comment-get" => "读取注释",
        "archive-properties" => "归档属性",
        "nested-open" => "打开内层归档",
        "nested-save" => "保存至外层",
        "external-edit" => "外部编辑",
        "external-save" => "保存编辑",
        "checksum" | "checksum-files" => "计算校验值",
        "checksum-manifest" => "核验清单",
        "repair" => "恢复 ZIP",
        "salvage-zip" => "取回选中项",
        "repair-rar" => "恢复 RAR",
        "file-split" => "分割文件",
        "file-combine" => "合并文件",
        "benchmark" => "引擎基准测试",
        "capabilities" => "格式与能力",
        _ => "处理归档",
    };
    let name = leaf(if r.path.is_empty() {
        r.inputs.first().map_or("", String::as_str)
    } else {
        &r.path
    });
    if name.is_empty() {
        action.to_owned()
    } else {
        format!("{action}  ·  {}", caption(name))
    }
}
impl Work {
    pub fn running(&self) -> usize {
        self.jobs.iter().filter(|j| j.running()).count()
    }
    pub fn job(&self, id: u64) -> Option<&Job> {
        self.jobs.iter().find(|j| j.id == id)
    }
    pub fn recent_job(&self) -> Option<&Job> {
        self.jobs
            .iter()
            .rev()
            .find(|j| j.running())
            .or_else(|| self.jobs.last())
    }
    pub fn start(
        &mut self,
        ticket: Ticket,
        intent: Intent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.admit(ticket, intent, None, w, cx)
    }
    fn finished(
        &mut self,
        id: u64,
        intent: Intent,
        retry: Option<Ticket>,
        result: Result<Output, Box<Failure>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.jobs.iter().position(|j| j.id == id) else {
            return;
        };
        let saving = matches!(&intent, Intent::Saved);
        // A progress sheet may have been opened manually from history.
        // Carry its own return target across the replacement in that case.
        let return_to_search = self
            .form
            .as_ref()
            .map_or(self.jobs[index].from_tool_search, |f| {
                f.displays_job(id) && f.return_to_tool_search
            });
        let cancelled_review = self
            .cancelled_review
            .take_if(|review| review.job == id)
            .is_some_and(|review| review.available(self));
        let showing = self.replace_running_details(id, w, cx);
        if let Intent::Browse(info) = &intent
            && let Some((tab_id, epoch)) = info.refresh
            && !self
                .tabs
                .iter()
                .any(|tab| tab.matches_listing(tab_id, epoch, &self.jobs[index].path))
        {
            // A superseded error must not request a password for an older
            // view. Drop large, unused listings away from the UI thread.
            self.jobs.remove(index);
            cx.background_executor()
                .spawn(async move { drop(result) })
                .detach();
            self.advance(w, cx);
            if self.closing && self.running() == 0 {
                self.finish_close(w, cx);
            }
            cx.notify();
            return;
        }
        if matches!(intent, Intent::Drag(_)) {
            self.drag.reset();
        }
        let result = dispatch::discard_cancelled_listing(
            result,
            self.closing || self.jobs[index].cancelling(),
            |data| {
                cx.background_executor()
                    .spawn(async move { drop(data) })
                    .detach();
            },
        );
        let result = if let Intent::Clipboard { files, generation } = &intent {
            let cancelled =
                self.closing || self.jobs[index].cancelling() || !generation.current(cx);
            copy::publish(result, cancelled, || {
                generation.publish_files(files.clone(), self.hwnd, cx)
            })
        } else {
            result
        };
        if let Some(session) = deep::returned_session(&result) {
            for previous in &mut self.jobs[..index] {
                previous.supersede(session);
            }
        }
        let extracting = matches!(intent, Intent::Extract { .. });
        if !self.shell && extracting && !matches!(&result, Ok(Output::Receipt(_))) {
            self.extraction_close.finished(false);
        }
        let job = &mut self.jobs[index];
        let defaults = job.defaults.take();
        job.elapsed = Some(job.start.elapsed());
        job.control = None;
        let path = job.path.clone();
        let mut proceed = true;
        match result {
            Ok(Output::Directory(data)) => {
                let choice = job.open_choice;
                self.jobs.remove(index);
                if let Intent::Browse(mut info) = intent {
                    info.queued = choice;
                    self.loaded(path, info, data, w, cx);
                }
            }
            Ok(Output::Receipt(value)) => {
                job.status = if (self.shell || extracting) && value["cancelled"] == true {
                    "已取消"
                } else {
                    dispatch::outcome::status(&value, job.expected_recycle)
                };
                job.output = output_path(&value);
                if let Intent::Checksums(expected) = &intent {
                    job.compare = expected.clone();
                }
                if job.operation == "extract" && dispatch::outcome::skipped(&value).is_some() {
                    // Discard the previous full selection. Even a different
                    // submission path cannot expand a skip-only retry.
                    job.retry = retry.map(|mut ticket| {
                        ticket.request.require_selection = true;
                        ticket.request.options.selected = Vec::new();
                        (ticket, intent.clone())
                    });
                }
                job.receipt = Arc::new(value);
                proceed = !job.issue();
                if self.shell {
                    self.shell_queue
                        .finished(id, QueueOutcome::receipt(&job.receipt, false, !proceed));
                }
                let report = job.properties.is_none();
                let complete = extracting
                    && proceed
                    && defaults::complete(job.status, &job.receipt, job.deep.is_some());
                // Compute side effects after preserving any retry draft. A retry
                // is a separate operation and must make its own close decision.
                let mut intent = intent;
                if !self.shell
                    && let Intent::Extract { open, close } = &mut intent
                {
                    *open &= complete;
                    *close = self.extraction_close.finished(*close && complete);
                }
                if let Some(choice) = defaults.filter(|_| complete) {
                    self.apply_extraction_choice(id, *choice);
                }
                if report {
                    self.on_receipt(id, intent, showing, w, cx);
                }
            }
            Err(failure) => {
                let Failure {
                    message,
                    cancelled,
                    progress,
                    receipt,
                } = *failure;
                job.progress = progress;
                job.status = if cancelled { "已取消" } else { "失败" };
                job.error = message.clone();
                if let Some(result) = receipt {
                    job.output = output_path(&result);
                    job.receipt = Arc::new(result);
                }
                if self.shell {
                    self.shell_queue
                        .finished(id, QueueOutcome::receipt(&job.receipt, true, true));
                }
                if let Some(c) = &job.creation {
                    job.output = if job.receipt["output_unconfirmed"] == true {
                        c.series
                            .items
                            .get(c.series.current())
                            .map(|item| parent(&item.path))
                            .unwrap_or_default()
                    } else {
                        c.series.first_output().unwrap_or_default().to_owned()
                    };
                }
                if let Some(partial) = &job.progress.partial_output {
                    job.output = partial.destination.clone();
                }
                let visible_open = self.pending.accepts(job.open_choice);
                let needs_password =
                    !cancelled && qzip_core::engine_password::password_error(&message);
                if matches!(intent, Intent::Drag(_) | Intent::Clipboard { .. }) {
                    job.progress.partial_output = None;
                    job.output.clear();
                    job.receipt = Arc::new(Value::Null);
                    if let Intent::Clipboard { files, .. } = intent {
                        cx.background_executor()
                            .spawn(async move { drop(files) })
                            .detach();
                    }
                } else if let Some(retry) = retry
                    && (!matches!(intent, Intent::External) || needs_password)
                    && job.progress.partial_output.is_none()
                    && job.receipt.is_null()
                {
                    let mut intent = intent;
                    if let Intent::Browse(ref mut opening) = intent {
                        opening.password = None;
                        // A retry will be a new, explicit request.
                        opening.queued = None;
                    }
                    job.retry = Some((retry, intent));
                }
                let incomplete = job
                    .progress
                    .partial_output
                    .as_ref()
                    .map(messages::partial_output);
                let adding = matches!(job.retry, Some((_, Intent::Add { .. })));
                let password = !adding && job.retry.is_some() && needs_password;
                let current = (cancelled_review && cancelled && incomplete.is_some())
                    || ((visible_open || showing)
                        && job
                            .origin
                            .is_none_or(|origin| origin.can_continue(self, showing)));
                if saving {
                    self.session_written(id, false, w, cx);
                }
                let prompting = password && current && self.form.is_none() && !self.closing;
                if !prompting {
                    self.release_failed_listing(id, cx);
                }
                if adding && current && self.form.is_none() && !self.closing {
                    if self.restore_add(id, w, cx).is_err() {
                        self.job_details(id, w, cx);
                    }
                } else if prompting {
                    self.password_retry(id, w, cx);
                } else if current
                    && (!cancelled || incomplete.is_some())
                    && !self.closing
                    && self.form.is_none()
                {
                    self.job_details(id, w, cx);
                } else if !self.shell
                    && !(self.closing && self.closing_jobs.contains(&id) && incomplete.is_some())
                {
                    self.notify(
                        incomplete.unwrap_or_else(|| {
                            if cancelled {
                                "已取消任务。".into()
                            } else {
                                message
                            }
                        }),
                        cx,
                    );
                }
                proceed = !self.shell;
            }
        }
        if let Some(c) = self
            .jobs
            .iter_mut()
            .find(|job| job.id == id && job.status == "已完成")
            .and_then(|job| job.creation.as_mut())
            .and_then(Arc::get_mut)
        {
            c.release_inputs(cx);
        }
        if showing && !self.closing && self.form.is_none() && self.job(id).is_some() {
            self.job_details(id, w, cx);
        }
        if return_to_search {
            self.link_tool_result(id);
        }
        if proceed {
            self.advance(w, cx);
        }
        if self.closing && self.running() == 0 {
            self.finish_close(w, cx);
        }
        cx.notify();
    }
    pub(in crate::app) fn review_has_changed(&self, job: &Job) -> bool {
        job.receipt["archive_revision"]
            .as_str()
            .is_some_and(|token| {
                !self.tab().is_some_and(|tab| {
                    !tab.stale
                        && tab.path == job.path
                        && tab.data.listing.archive_revision.as_deref() == Some(token)
                })
            })
    }

    fn on_receipt(
        &mut self,
        id: u64,
        intent: Intent,
        showing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(job) = self.job(id) else { return };
        let value = &job.receipt;
        let origin = job.origin;
        let out = job.output.clone();
        let path = job.path.clone();
        let cancelled = job.status == "已取消";
        let problem = job.issue() || cancelled;
        let message = if problem {
            format!("{}  ·  {}", job.label, job.status)
        } else if let Some(n) = value["files"].as_u64() {
            format!("{}  ·  {n} 个文件", job.status)
        } else if job.operation == "repair-rar" && value["verified"] == true {
            "恢复副本已通过完整性检查".to_owned()
        } else if value["verified"] == true {
            "已创建并通过完整性检查".to_owned()
        } else if value["valid"] == true && job.operation == "test" && self.review_has_changed(job)
        {
            format!("{}  ·  先前版本的完整性检查通过", caption(leaf(&job.path)))
        } else if value["valid"] == true {
            "完整性检查通过".to_owned()
        } else {
            format!("{}  ·  {}", job.label, job.status)
        };
        match intent {
            Intent::Nested => {
                self.nested_opened(id, job.open_choice, w, cx);
                return;
            }
            Intent::Mutate | Intent::Add { .. } => dispatch::archive_changed(&path, cx),
            Intent::External => {
                if job
                    .origin
                    .is_some_and(|origin| origin.can_continue(self, showing))
                {
                    self.sessions(w, cx);
                } else if !self.closing {
                    self.notify("已打开工作副本，可在“编辑中的文件”中检查更改。", cx);
                }
                return;
            }
            Intent::Saved => self.session_written(id, !problem, w, cx),
            Intent::Extract { open, close } => {
                let mut removed: Vec<String> = value["recycled_originals"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.as_str().map(String::from))
                    .collect();
                if value["recycled"] == true {
                    removed.push(path);
                }
                for removed in removed {
                    self.forget_recycled(&removed, w, cx);
                }
                if !problem
                    && open
                    && !out.is_empty()
                    && !isolated()
                    && self.shell_queue.may_reveal(id)
                {
                    self.reveal(out, w, cx);
                }
                if close
                    && !problem
                    && self.running() == 0
                    && !self.receiving_archives()
                    && self.pending.waiting() == 0
                    && !self.pending_shell()
                    && self.shell_queue.may_close()
                    && self.form.is_none()
                    && !self.jobs.iter().any(|j| j.issue())
                {
                    if self.request_close(w, cx) {
                        w.remove_window();
                    }
                    return;
                }
            }
            Intent::Drag(_) => {
                self.announce("文件已交给目标位置复制。", cx);
                return;
            }
            Intent::Clipboard { .. } => {
                self.announce("已复制选中的文件", cx);
                return;
            }
            Intent::Comment(owner) => {
                if !owner.current(self) {
                    self.announce("当前窗口已切换，请在原标签重新打开注释。", cx);
                } else if let Some(text) = value["comment"].as_str() {
                    self.edit_comment(text.to_owned(), value["keep_utf8"] == true, w, cx);
                } else {
                    self.error("未能读取 ZIP 注释。", cx);
                }
                return;
            }
            Intent::Repack => {
                let foreground = job
                    .origin
                    .is_some_and(|origin| origin.can_continue(self, showing));
                self.finish_repack(id, foreground, w, cx);
                return;
            }
            Intent::Create(c) if c.group() => {
                // The compact window already presents the entire summary.
                // A second copy would sit over its result and close buttons.
                if !self.shell {
                    self.notify_job(id, c.summary(), cx);
                }
                return;
            }
            Intent::Details
            | Intent::InnerRepair { .. }
            | Intent::Recheck(_)
            | Intent::Checksums(_) => {
                if job.origin.is_none_or(|origin| origin.available(self))
                    && self.form.is_none()
                    && !self.closing
                {
                    self.job_details(id, w, cx);
                } else if !self.closing {
                    self.notify_job(id, message, cx);
                }
                return;
            }
            _ => {}
        }
        if problem
            && !cancelled
            && self.form.is_none()
            && !self.closing
            && origin.is_none_or(|owner| owner.can_continue(self, showing))
        {
            self.job_details(id, w, cx);
        } else if !self.shell {
            self.notify_job(id, message, cx);
        }
    }

    pub fn request_close(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        self.close_after_review(&[], w, cx)
    }

    pub(super) fn close_after_review(
        &mut self,
        reviewed: &[u64],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.claim_startup(w, cx);
        if self.drag.active() {
            self.cancel_gesture();
            return false;
        }
        if self.closing || self.writing() {
            return false;
        }
        if !self.shell
            && cx
                .windows()
                .iter()
                .any(|h| h.window_id() != Window::window_handle(w).window_id())
        {
            if self.running() > 0 {
                // Keep the workbench reachable for pending confirmations and
                // cancellation. Never cancel another window's jobs by surprise.
                w.minimize_window();
            } else {
                self.hidden_for_tools = true;
                hide_window(w, cx);
            }
            return false;
        }
        if self.running() > 0
            || desktop::jobs::running()
            || desktop::batch_resume::running()
            || (self.shell && (!self.shell_queue.is_empty() || self.waiting_compressions() != 0))
        {
            self.confirm_exit(w, cx);
            return false;
        }
        if desktop::nested::has_sessions() {
            self.close_requested(Vec::new(), true, w, cx);
            return false;
        }
        if self.receiving_archives() {
            self.confirm_exit(w, cx);
            return false;
        }
        if self.confirm_paused_exit(reviewed, w, cx) {
            return false;
        }
        if !desktop::try_close() || !self.close_inbox_if_idle() {
            self.confirm_exit(w, cx);
            return false;
        }
        self.closing = true;
        true
    }
    pub fn cancel_exit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(deliveries) = &self.deliveries {
            deliveries.set_closing(true);
        }
        self.picking_archives = false;
        self.closing = true;
        qing_zip::batch::cancel_active();
        self.pending.clear();
        self.shell_queue.abandon();
        self.shell_inputs.clear();
        self.partial_groups.clear();
        self.launch_issues.clear();
        for job in &self.jobs {
            let _ = job.cancel();
        }
        self.form = None;
        if self.running() == 0 {
            self.finish_close(w, cx);
        }
        cx.notify();
    }
    pub fn finish_close(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.review_stopped_outputs(w, cx) {
            return;
        }
        let check = cx
            .background_executor()
            .spawn(async { desktop::cancel_and_close() });
        cx.spawn_in(w, async move |this, cx| {
            let result = check.await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.closing = false;
                let paused = v.jobs.iter().any(|job| job.active_session().is_some());
                if let Some(deliveries) = &v.deliveries
                    && (paused || !matches!(result, Ok(true)))
                {
                    deliveries.set_closing(false);
                    if deliveries.pending() {
                        v.drain(w, cx);
                    }
                }
                match result {
                    Ok(true) if paused => {
                        // The last receipt may contain a resumable snapshot
                        // which was not available in the cancellation dialog.
                        if v.request_close(w, cx) {
                            w.remove_window();
                        }
                    }
                    Ok(true) => w.remove_window(),
                    Ok(false) => {
                        v.abandon_session_close();
                        v.close_requested(Vec::new(), true, w, cx);
                    }
                    Err(e) => v.error(e, cx),
                }
            });
        })
        .detach();
    }
}

pub(super) fn output_path(value: &Value) -> String {
    if value["deep_session"].is_u64() {
        // The engine falls back to the requested destination before the
        // first publication. Only outputs are confirmed directories.
        return value["outputs"]
            .as_array()
            .and_then(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .find(|s| !s.is_empty())
            })
            .unwrap_or_default()
            .to_owned();
    }
    value["output_directory"]
        .as_str()
        .or_else(|| value["directory"].as_str())
        .or_else(|| value["destination"].as_str())
        .or_else(|| value["outputs"].get(0).and_then(Value::as_str))
        .or_else(|| value["output"].as_str())
        .unwrap_or_default()
        .to_owned()
}
