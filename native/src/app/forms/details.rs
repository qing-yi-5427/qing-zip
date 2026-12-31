use super::*;
mod atime;
mod continuation;
mod extraction;
mod output_copy;
pub(super) use output_copy::CopyWatch;
mod records;
mod recovery;
mod reports;
mod volumes;
pub(super) use records::{RecordRows, Records};

fn retry_notice(supplied_password: bool, diagnostic: &str) -> Option<&'static str> {
    (supplied_password && qzip_core::engine_password::password_error(diagnostic))
        .then_some("上次未能完成验证，请核对密码和压缩包完整性。")
}

const REFRESH_HINT: &str = "关闭详情，回到原标签页，在“压缩包更多操作”中刷新后再试。";

/// Keep the failed ticket, including the attempted encoding, for history
/// and nested-session cleanup. Never remove its revision to force a retry.
fn needs_refresh(ticket: &Ticket, error: &str) -> bool {
    let request = &ticket.request;
    matches!(request.operation.as_str(), "test" | "list")
        && request.options.reviewed_archive.is_some()
        && error == qzip_core::engine::ReviewedInput::STALE
}

fn has_skips(job: &Job) -> bool {
    job.operation == "extract" && job.receipt["skipped"].as_u64().is_some_and(|n| n > 0)
}
fn can_retry_skips(job: &Job) -> bool {
    has_skips(job) && job.retry.is_some()
}
const INCOMPLETE_SKIPS: &str =
    "跳过记录不完整，无法只重试这些项目。请核对目标目录，重新选择要解压的文件。";

impl Work {
    pub(crate) fn password_retry(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        self.prompt_retry(id, None, w, cx);
    }

    fn prompt_retry(
        &mut self,
        id: u64,
        revised: Option<Ticket>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An external editor can launch another program. Always return to
        // the original review form instead of replaying that request.
        if self.job(id).is_some_and(|j| j.operation == "external-edit") {
            self.prompt_external_retry(id, w, cx);
            return;
        }
        let mut f = self.form(FormType::Password(id), "需要密码", "继续");
        f.ticket = revised.map(Box::new);
        let Some(job) = self.job(id) else { return };
        if let jobs::RecoverySource::InnerZip { display, .. } = &job.recovery_source {
            f.pair("内层归档", caption(display));
        } else {
            f.pair("压缩包", caption(leaf(&job.path)));
        }
        if let Some(message) = retry_notice(job.supplied_password, &job.error) {
            f.warn(message);
        }
        f.password(String::new(), false, cx);
        f.focus = Some("password");
        if job.operation.contains("extract") {
            f.check(
                "remember-password",
                "成功解压后保存使用过的密码",
                self.prefs.remember,
            );
        }
        self.show(f, w, cx);
    }
    pub(super) fn retry_password(
        &mut self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().unwrap();
        let password = f.credential(cx).ok_or("请输入密码。")?;
        let (mut ticket, mut intent) = self
            .job(id)
            .and_then(|j| j.retry.clone())
            .ok_or("任务已经过期。")?;
        if let Some(changed) = f.ticket.as_deref() {
            ticket = changed.clone();
        }
        ticket.request.password_id = None;
        ticket.request.options.password = Some(password.clone());
        ticket.remember = f.checked("remember-password");
        if let Intent::Browse(opening) = &mut intent {
            opening.password = Some(password);
        }
        self.launch_retry(id, ticket, intent, w, cx)
    }
    /// Replace an open progress sheet in place. Preserve a covered editor
    /// and its focus target when a background job completes.
    pub(crate) fn replace_running_details(
        &mut self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.form.as_ref().map(|f| &f.kind), Some(FormType::Job(job)) if *job == id) {
            return false;
        }
        if let Some(mut form) = self.form.take() {
            form.release_images(w);
            self.form = form.parent.map(|p| *p);
        }
        self.popup = None;
        w.focus(&self.root);
        cx.notify();
        true
    }

    pub(crate) fn job_details(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        let mut f = self.form(FormType::Job(id), "任务详情", "");
        let Some(j) = self.job(id) else { return };
        f.width = 644.;
        f.title = j.label.clone();
        f.data = Value::from(id);
        // Direct extraction may include the retained count and destination
        // in its raw cancellation reason. Show the structured receipt once
        // and keep the full engine report available on demand.
        let retained_on_cancel = j.status == "已取消" && j.progress.partial_output.is_some();
        let guidance = messages::guidance(&j.error);
        let technical = retained_on_cancel || guidance.is_some();
        if let Some(overview) = &j.properties {
            f.title = "压缩包属性".into();
            if self.review_has_changed(j) {
                f.note("以下内容对应读取属性时的压缩包版本。");
            }
            f.property_subject(&j.path, overview.nested_name.as_deref());
            f.property_totals(overview.summary);
            f.section("格式属性");
        }
        if let Some(source) = j.rechecks {
            if let Some(parent) = self.job(source) {
                f.pair("来源任务", parent.label.clone());
            }
            f.note("本次单独检查该位置的文件。即使文件已更换，原任务的记录也会保留。");
        }
        if j.running() {
            f.add(Part::Activity(id));
        } else if j.properties.is_none() || j.status != "已完成" {
            f.add(Part::Outcome(j.status, j.headline()));
        }
        if self.shell_queue.held(id) && !self.shell_queue.is_empty() {
            f.note(format!(
                "解压队列已暂停，还有 {} 个压缩包。关闭详情后可以管理等待项。",
                self.shell_queue.len()
            ));
        }
        let resumable = !j.running() && j.active_session().is_some();
        if resumable {
            self.deep_session_controls(&mut f, j, cx);
            records::attach(&mut f, &j.receipt, true);
            f.section("任务信息");
        }
        let group = j.creation.as_ref().is_some_and(|c| c.group());
        if j.properties.is_none() && !group && !j.path.is_empty() && j.path != j.output {
            if let jobs::RecoverySource::InnerZip { display, .. } = &j.recovery_source {
                f.pair("内层归档", caption(display));
            } else if matches!(j.operation.as_str(), "nested-save" | "external-save") {
                // A work copy lives below a private temporary directory.
                // Only the active name belongs in the save result.
                let name = self
                    .tabs
                    .iter()
                    .find(|t| t.path == j.path)
                    .map_or_else(|| leaf(&j.path), |t| t.name.as_str());
                f.pair("工作副本", caption(name));
            } else {
                f.pair("路径", caption(&j.path));
            }
        }
        if !group && !j.output.is_empty() && j.progress.partial_output.is_none() {
            f.pair("结果", caption(&j.output));
        }
        if j.running() {
            if j.properties.is_some() {
                f.button(Action::Cancel(id), "取消读取", "close");
            } else {
                f.shortcuts([
                    (Action::Cancel(id), "取消任务", "close"),
                    (Action::Dialog("refresh-job"), "刷新进度", "refresh"),
                ]);
            }
        } else {
            let v = &j.receipt;
            if j.operation == "external-edit" && j.status == "已完成" && !j.issue() {
                f.button(Action::Sessions, "编辑中的文件", "edit");
            }
            if j.repack_folder().is_some() {
                f.button(
                    Action::Dialog("continue-repack"),
                    "从解出目录新建压缩包…",
                    "create",
                );
                f.note("新包将使用目录中现有的文件，压缩前请核对内容。");
            }
            if !j.error.is_empty() && !retained_on_cancel {
                f.warn(guidance.unwrap_or_else(|| messages::diagnostic(&j.error)));
            }
            if let Some(p) = &j.progress.partial_output {
                f.warn(messages::partial_output(p));
                f.note("请先核对输出目录，再决定是否重新操作。");
            }
            let historical = records::historical(&j.operation, v);
            records::summary(&mut f, v, historical);
            if v["valid"] == true {
                f.text(if j.operation == "checksum-manifest" {
                    "清单列出的文件均已通过核对。"
                } else {
                    "完整性检查通过。"
                });
                if j.operation == "test" && self.review_has_changed(j) {
                    f.note("此结果对应发起检查时的压缩包版本。");
                }
            }
            if !group && j.operation != "repair-rar" && v["verified"] == true {
                f.text("新建压缩包已通过完整性检查。");
                if let Some(total) = v["archive_bytes"].as_u64() {
                    let label = if v["outputs"].as_array().is_some_and(|a| a.len() > 1) {
                        "分卷合计"
                    } else {
                        "压缩包大小"
                    };
                    f.pair(label, format!("{}  ·  {total} 字节", bytes(total)));
                }
            }
            if group && let Some(series) = &j.creation {
                let count = series
                    .series
                    .items
                    .iter()
                    .filter(|item| item.receipt().is_some_and(|r| r.warning.is_some()))
                    .count();
                if count > 0 {
                    f.warn(format!(
                        "{count} 个压缩包的输入访问时间保护未能全部确认。选择对应行可查看详情。"
                    ));
                }
            } else if let Some(warning) = dispatch::outcome::AtimeWarning::from_report(v) {
                // Best-effort input access times keep the task open. A matching
                // update receipt separately confirms the archive operation.
                if j.operation == "add" && !j.path.is_empty() && v["updated"] == j.path {
                    f.text("压缩包已按所选方式更新。");
                }
                f.show_input_time_warning(&warning);
            } else if let Some(summary) = v["input_atime"]["summary"].as_str() {
                f.note(summary);
            }
            if v["archive_verified"] == false {
                f.warn("仅对救援的条目完成校验，无法确认整个归档完整。");
            }
            for (key, label) in [
                ("verified_selection", "已校验并救援"),
                ("files", "文件"),
                ("skipped", "跳过"),
                ("renamed", "自动改名"),
                ("archives", "解压包数"),
                ("max_depth", "最大深度"),
                ("bytes", "已写入字节"),
                ("decoded_files", "已解码文件"),
                ("decoded_bytes", "累计解码字节"),
                ("verified_output_bytes", "已验证字节"),
                ("recycled_sources", "已回收来源"),
            ] {
                if let Some(n) = v[key].as_u64() {
                    let name = match (key, j.operation.as_str()) {
                        ("files", "file-split" | "file-combine") => "分块数",
                        ("bytes", "file-split") => "原始字节",
                        ("bytes", "file-combine") => "合并字节",
                        _ => label,
                    };
                    f.pair(name, n.to_string());
                }
            }
            if matches!(j.operation.as_str(), "extract" | "salvage-zip")
                || j.operation.starts_with("deep-")
            {
                let recycled =
                    v["recycled"] == true || v["recycled_sources"].as_u64().unwrap_or(0) > 0;
                let retained = v["retained_originals"].as_array().filter(|r| !r.is_empty());
                if let Some(files) = retained {
                    f.warn(format!("已保留 {} 个原包。", files.len()));
                    for path in files.iter().take(5).filter_map(Value::as_str) {
                        f.note(caption(path));
                    }
                }
                f.pair(
                    if historical {
                        "当时的原包状态"
                    } else {
                        "原包"
                    },
                    if v["recycle_uncertain"] == true {
                        "回收结果未确认，请检查原位置和回收站"
                    } else if recycled && retained.is_some() {
                        "已部分移到回收站"
                    } else if recycled {
                        "已移到回收站"
                    } else if v["recycle_pending"] == true && historical {
                        "尚未决定是否回收"
                    } else if v["recycle_pending"] == true {
                        "待完整性检查后决定"
                    } else {
                        "已保留"
                    },
                );
            }
            if let Some(writes) = v["written_parents"]
                .as_array()
                .filter(|paths| !paths.is_empty())
            {
                f.pair("写回进度", format!("已写回 {} 层", writes.len()));
            } else if v["unchanged"] == true {
                f.note("内容未改变，原包保持不变。");
            }
            for (name, key) in [
                ("恢复记录", "recovery_warning"),
                (
                    if historical {
                        "当时的发布错误"
                    } else {
                        "发布"
                    },
                    "publish_error",
                ),
                ("回收", "recycle_error"),
                ("密码本", "password_book_error"),
            ] {
                if let Some(e) = v[key].as_str() {
                    f.warn(format!("{name}   ·   {e}"));
                }
            }
            if let Some((path, current)) = records::recovery(&j.operation, v) {
                if current {
                    f.pair("恢复目录", caption(path));
                    f.button(Action::Dialog("job-location"), "查看恢复目录", "folder");
                } else {
                    f.pair("当时的恢复目录", caption(path));
                }
            }
            if !resumable {
                if j.receipt.is_null()
                    && let Some(session) = j.deep.as_ref().and_then(|d| d.session)
                    && let Some(owner) = self
                        .jobs
                        .iter()
                        .find(|j| j.active_session() == Some(session))
                {
                    // A rejected attempt did not update the session. Reopen
                    // its current node instead of resubmitting a stale skip.
                    f.button(Action::Task(owner.id), "返回待处理会话", "refresh");
                }
                reports::append(&mut f, j, cx);
                if can_retry_skips(j) {
                    // The exception list may fill the entire scrolling body.
                    // The pinned action only opens the confirmation sheet.
                    f.cancel = "关闭".into();
                    f.submit = "仅重试已跳过的项目".into();
                } else if has_skips(j) {
                    f.warn(INCOMPLETE_SKIPS);
                } else if matches!(j.recovery_source, jobs::RecoverySource::InnerZip { .. })
                    && j.error == qzip_core::engine::ReviewedInput::STALE
                    && j.retry.is_some()
                {
                    f.note("内层归档已变化。请从刷新后的标签重新发起修复。");
                } else if let Some((ticket, _)) = &j.retry
                    && needs_refresh(ticket, &j.error)
                {
                    if j.operation == "list" {
                        let page = ticket
                            .request
                            .options
                            .codepage
                            .map_or_else(|| "自动识别".to_owned(), |code| format!("CP {code}"));
                        f.pair("未应用的编码", page);
                    }
                    f.note(REFRESH_HINT);
                } else if let Some((ticket, _)) = &j.retry {
                    if j.operation == "extract" {
                        extraction::fields(&mut f, j, ticket, cx);
                        if j.recoverable_selection().is_some() {
                            f.button(
                                Action::Dialog("salvage"),
                                "尝试救援已选 ZIP 条目…",
                                "repair",
                            );
                        }
                    }
                    f.submit = "重试".into();
                    if volumes::needs_volume(j) {
                        f.submit = "补齐分卷…".into();
                    } else if matches!(j.operation.as_str(), "repair" | "repair-rar") {
                        if j.error == qzip_core::engine::ReviewedInput::STALE {
                            f.note("原包版本已变化。请从刷新后的标签重新发起修复，或另选来源。");
                        }
                        f.submit = "调整恢复设置…".into();
                    } else if j.operation == "add" {
                        f.submit = "恢复添加清单".into();
                    } else if j.operation == "external-edit" {
                        f.submit = "重新确认外部编辑…".into();
                    } else if qzip_core::engine_password::password_error(&j.error) {
                        f.submit = "输入密码".into();
                    }
                }
                volumes::offer_recovery(&mut f, j);
            }
            if let Some(c) = &j.creation {
                c.append(&mut f);
            }
            if let Some(source) = j.rechecks.filter(|source| self.job(*source).is_some()) {
                f.button(Action::Task(source), "查看原任务", "history");
            } else if (j.creation.is_some()
                || matches!(j.operation.as_str(), "repair" | "repair-rar"))
                && let Some(last) = self
                    .jobs
                    .iter()
                    .rev()
                    .find(|check| check.rechecks == Some(id))
            {
                f.pair(
                    "最近单独复查",
                    format!("{}  ·  {}", caption(leaf(&last.path)), last.status),
                );
            }
            // An interrupted publication may only provide a folder to
            // inspect. Only a real output receipt can enable archive actions.
            if let Some(c) = j
                .creation
                .as_ref()
                .filter(|c| c.series.first_output().is_some())
            {
                let mut actions = vec![
                    (Action::Dialog("job-open"), "打开新包", "open"),
                    (Action::Dialog("check-created"), "重新检查", "shield"),
                ];
                if c.series
                    .items
                    .iter()
                    .any(|item| item.copy_source().is_some())
                {
                    actions.push((Action::Dialog("copy-created"), "复制文件", "copy"));
                } else {
                    f.text("无法确认创建时的文件版本。请到保存位置核对后再复制。");
                }
                f.shortcuts(actions);
            }
        }
        if !j.error.is_empty() && technical {
            f.check("technical", "技术信息", false);
            f.show_when("technical", |f| f.text(messages::diagnostic(&j.error)));
        }
        let copy = (Action::Dialog("copy-job"), "复制任务详情", "copy");
        let partial =
            j.progress.partial_output.is_some() || j.receipt["output_unconfirmed"] == true;
        if (!group || partial) && !j.running() && !j.output.is_empty() {
            let label = if partial {
                "检查输出目录"
            } else {
                "打开结果位置"
            };
            f.shortcuts([(Action::ShowOutput(id), label, "folder"), copy]);
        } else {
            f.shortcuts([copy]);
        }
        self.show(f, w, cx);
    }
    pub(super) fn retry_job(
        &mut self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let job = self.job(id).ok_or("任务不存在。")?;
        if has_skips(job) {
            return self.job_action("retry-skips", w, cx);
        }
        if job
            .retry
            .as_ref()
            .is_some_and(|(ticket, _)| needs_refresh(ticket, &job.error))
        {
            return Err(REFRESH_HINT.into());
        }
        if job.active_session().is_some() {
            let action = if continuation::expired_source(&job.receipt).is_some() {
                "deep-end"
            } else {
                "deep-resume"
            };
            return self.job_action(action, w, cx);
        }
        if job.operation == "add" {
            return self.restore_add(id, w, cx);
        }
        if job.operation == "external-edit" {
            self.prompt_external_retry(id, w, cx);
            return Ok(());
        }
        if matches!(job.operation.as_str(), "repair" | "repair-rar") {
            let key = if job.operation == "repair-rar" {
                "rar"
            } else {
                "repair"
            };
            self.repair_from_job(key, id, w, cx)?;
            return Ok(());
        }
        let needs_password = qzip_core::engine_password::password_error(&job.error);
        let (ticket, intent) = self.retry_ticket(id, cx)?;
        if volumes::needs_volume(job) {
            return self.volume_sheet(ticket, w, cx);
        }
        if needs_password {
            // Keep the edited destination and collision policy with this
            // prompt. Cancel returns to the review sheet without losing them.
            self.prompt_retry(id, Some(ticket), w, cx);
            return Ok(());
        }
        self.launch_retry(id, ticket, intent, w, cx)
    }
    pub(super) fn job_action(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if key == "copy-job"
            && let Some(form) = self.form.as_mut()
        {
            form.stop_copying();
        }
        let f = self.form.as_ref().ok_or("任务面板已关闭。")?;
        let id = f.data.as_u64().ok_or("任务已结束。")?;
        let job = self.job(id).ok_or("此任务已清除。")?;
        let v = &job.receipt;
        match key {
            "continue-repack" => {
                let folder = job
                    .repack_folder()
                    .ok_or("没有可重新打包的完整解压结果。")?;
                self.show_create(vec![folder.to_owned()], w, cx);
            }
            "refresh-job" => {
                self.replace_running_details(id, w, cx);
                self.job_details(id, w, cx);
            }
            "copy-job" => {
                if !Records::current(f, v) {
                    return Err("任务已续接，请重新打开详情。".into());
                }
                let (mut text, pending_at) = reports::plain(f);
                if f.manifest.is_some() || f.extraction_receipt.is_some() {
                    return self.copy_report(f, text, pending_at, w, cx);
                }
                if job.running() {
                    text.push_str(&format!("\r\n{}", job.activity_text()));
                }
                if matches!(job.operation.as_str(), "nested-save" | "external-save") {
                    text.push_str(&format!("\r\n工作路径    {}", caption(&job.path)));
                }
                clipboard::write_text(text, self.hwnd, cx)?;
                self.announce_form("已复制任务详情", cx);
            }
            "job-location" => {
                let Some((path, true)) = records::recovery(&job.operation, v) else {
                    return Err("恢复目录已过期，请查看最新任务。".into());
                };
                self.reveal(path.into(), w, cx);
            }
            "deep-records" => {
                if !f.displays_job(id) || job.active_session().is_none() || !Records::current(f, v)
                {
                    return Err("会话已更新，请查看最新任务。".into());
                }
                return self.show_records(Arc::clone(v), w, cx);
            }
            "copy-created" => return self.copy_created(id, w, cx),
            "creation-item" => return self.creation_item(id, w, cx),
            "creation-retry" => return self.retry_creation(id, w, cx),
            "job-open" | "check-created" => {
                let path = if let Some(c) = &job.creation {
                    c.output(f)?
                } else if matches!(job.operation.as_str(), "repair" | "repair-rar") {
                    recovery::archive(&job.operation, v)
                        .ok_or("无法确认恢复文件，请检查结果位置。")?
                        .to_owned()
                } else {
                    return Err("没有已确认写出的压缩包，请检查目标目录。".into());
                };
                self.done(w, cx);
                if key == "job-open" {
                    self.enqueue(vec![path], w, cx);
                } else {
                    self.start(request("test", &path).into(), Intent::Recheck(id), w, cx);
                }
            }
            "repair-job" | "rar-job" => {
                self.repair_from_job(if key == "rar-job" { "rar" } else { "repair" }, id, w, cx)?;
            }
            "retry-skips" if has_skips(job) => {
                let selection = dispatch::outcome::skipped(v).ok_or(INCOMPLETE_SKIPS)?;
                let mut ticket = job.retry.as_ref().ok_or(INCOMPLETE_SKIPS)?.0.clone();
                let r = &mut ticket.request;
                ticket.recycle = false;
                r.smart = false;
                r.require_selection = true;
                r.dest = selection.destination.to_owned();
                r.options.reviewed_archive = Some(selection.revision.to_owned());
                r.options.selected = selection.names();
                r.options.overwrite = "rename".into();
                let n = r.options.selected.len();
                let mut confirm = self.form(
                    FormType::Confirm(Box::new((
                        ticket,
                        Intent::Extract {
                            open: false,
                            close: false,
                        },
                    ))),
                    "重试跳过项",
                    "开始重试",
                );
                confirm.text(format!(
                    "仅重试 {n} 项，仍有同名文件时为新文件改名。原包保留。"
                ));
                self.show(confirm, w, cx);
            }
            "deep-resume" | "deep-skip" | "deep-end" => {
                if key != "deep-end" && continuation::expired_source(v).is_some() {
                    return Err("压缩包已变化，请结束会话并重新选择。".into());
                }
                let session = job
                    .active_session()
                    .ok_or("该节点已处理，请在最新任务中继续。")?;
                let mut req = request(
                    if key == "deep-end" {
                        "deep-discard"
                    } else {
                        "deep-resume"
                    },
                    &job.path,
                );
                req.deep_session = Some(session);
                req.options.overwrite = f.get("overwrite").into();
                let mut ticket = Ticket::from(req);
                if key == "deep-end" {
                    let mut confirm = self.form(
                        FormType::Confirm(Box::new((ticket, Intent::Details))),
                        "结束深度解压",
                        "结束会话",
                    );
                    confirm.text("保留原压缩包和恢复目录。会话结束后无法再从此节点继续。");
                    self.show(confirm, w, cx);
                    return Ok(());
                }
                if let Some(deep) = job.deep.as_ref() {
                    ticket.request.deep = Some(deep.limits.clone());
                }
                if let Some(nodes) = v["pending"].as_array().filter(|n| !n.is_empty()) {
                    let i = f.index()?;
                    ticket.request.deep_node = Some(
                        nodes
                            .get(i)
                            .and_then(|node| node["node"].as_u64())
                            .and_then(|id| usize::try_from(id).ok())
                            .ok_or("无效的恢复节点。")?,
                    );
                    ticket.request.deep_skip = key == "deep-skip";
                    if !ticket.request.deep_skip {
                        ticket.request.options.password = f.credential(cx);
                        ticket.remember = ticket.request.options.password.is_some()
                            && f.checked("remember-password");
                    }
                    if f.checked("advanced") {
                        let mut limits = f.read_limits(cx)?;
                        limits.recovery_directory = ticket
                            .request
                            .deep
                            .take()
                            .and_then(|s| s.recovery_directory);
                        ticket.request.deep = Some(limits);
                    }
                } else if key == "deep-skip" {
                    return Err("没有可跳过的节点。".into());
                }
                ticket.recycle = !isolated()
                    && key != "deep-skip"
                    && f.recycle_action().is_some()
                    && v["recycle_pending"] == true;
                let intent = Intent::Extract {
                    open: f.checked("open"),
                    close: f.checked("close"),
                };
                self.done(w, cx);
                self.start(ticket, intent, w, cx);
            }
            "salvage" => return self.salvage_sheet(id, w, cx),
            "hash-copy" | "hash-copy-all" | "hash-filter" => return self.report_action(key, cx),
            _ => return Err("此任务无法安全重试。".into()),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Ticket, needs_refresh, retry_notice};
    use crate::app::request;

    #[test]
    fn only_expired_reviewed_read_drafts_require_a_new_choice() {
        let stale = qzip_core::engine::ReviewedInput::STALE;
        let mut ticket = Ticket::from(request("list", "fixture.zip"));
        assert!(!needs_refresh(&ticket, stale));
        ticket.request.options.reviewed_archive = Some("before".into());
        ticket.request.options.codepage = Some(437);
        for action in ["list", "test"] {
            ticket.request.operation = action.into();
            assert!(needs_refresh(&ticket, stale));
            assert!(!needs_refresh(&ticket, "password required"));
            assert!(!needs_refresh(&ticket, "operation cancelled"));
        }
        for action in ["extract", "add", "nested-open", "repair"] {
            ticket.request.operation = action.into();
            assert!(!needs_refresh(&ticket, stale));
        }
        assert_eq!(
            ticket.request.options.reviewed_archive.as_deref(),
            Some("before")
        );
        assert_eq!(ticket.request.options.codepage, Some(437));
    }

    #[test]
    fn password_prompt_distinguishes_missing_input_without_diagnosing_corruption() {
        assert!(retry_notice(false, "password required").is_none());
        assert!(retry_notice(true, "operation cancelled").is_none());
        assert!(retry_notice(true, "file already exists: wrong password.txt").is_none());
        assert!(retry_notice(true, "CRC failed").is_none());
        let hint = retry_notice(true, "incorrect password or damaged encrypted archive").unwrap();
        assert!(hint.contains("完整性"));
        assert_eq!(retry_notice(true, "wrong password"), Some(hint));
    }
}
