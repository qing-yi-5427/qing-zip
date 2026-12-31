//! Returning to the recovery list always requests a fresh engine snapshot.
//! Only the owning window may offer a continuation, never a saved path.
use super::*;
use qzip_core::engine::recovery_files::Folder;
use qing_zip::batch::holds::RecoveryList;

fn totals<'a>(items: impl Iterator<Item = &'a Folder>) -> String {
    let mut total = 0u64;
    let mut complete = true;
    let mut count = 0;
    for item in items {
        count += 1;
        complete &= item.complete;
        total = total.saturating_add(item.bytes);
    }
    let floor = if complete { "" } else { "至少 " };
    format!("{count} 个文件夹    ·    {floor}{}", bytes(total))
}

fn row_text(item: &Folder, state: &str) -> (String, String) {
    let stamp = i64::try_from(item.modified_ms)
        .ok()
        .filter(|&t| t > 0)
        .and_then(qing_model::display_timestamp_millis)
        .map(|s| format!("    ·    {s}"))
        .unwrap_or_default();
    let floor = if item.complete { "" } else { "至少 " };
    let name = item.id.strip_prefix("deep-").unwrap_or(&item.id);
    let short = name.chars().take(8).collect::<String>();
    (
        format!(
            "{state}    ·    {short}    ·    {floor}{} 个文件    ·    {floor}{}{stamp}",
            item.files,
            bytes(item.bytes)
        ),
        caption(&item.path),
    )
}

impl Form {
    pub(in crate::app::forms) fn sync_recovery_actions(&mut self) {
        let Some(list) = self.recovery.as_deref() else {
            return;
        };
        self.submit = match list.chosen().len() {
            0 => String::new(),
            n => format!("回收所选（{n}）…"),
        };
        let resume = self
            .selected
            .and_then(|i| list.rows().get(i))
            .is_some_and(|item| !item.busy && item.session.is_some());
        self.flags.insert("active-recovery", resume);
    }
}

impl Work {
    fn recovery_job(&self, session: u64) -> Option<u64> {
        self.jobs
            .iter()
            .rev()
            .find(|j| {
                !j.running()
                    && j.receipt["deep_session"] == session
                    && j.receipt["finished"] == false
                    && j.receipt["session_closed"] != true
            })
            .map(|j| j.id)
    }

    pub(in crate::app::forms) fn resume_recovery(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or("请先打开恢复目录。")?;
        let i = f.index()?;
        let session = f
            .recovery
            .as_ref()
            .and_then(|list| list.rows().get(i))
            .filter(|item| !item.busy)
            .and_then(|item| item.session)
            .ok_or("此目录没有可继续的会话。")?;
        if let Some(job) = self.recovery_job(session) {
            self.job_details(job, w, cx);
        } else if batch::restore_session(session, cx) {
            self.dismiss(w, cx);
        } else {
            return Err("会话已结束或正在处理，请刷新后重新查看。".into());
        }
        Ok(())
    }

    pub(in crate::app::forms) fn refresh_recovery(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next_id = self.id();
        let Some(f) = self
            .form
            .as_mut()
            .filter(|f| matches!(f.kind, FormType::Tool("recovery")) && !f.writing && !f.busy)
        else {
            return;
        };
        let prior = f.recovery.take();
        let last = prior
            .as_ref()
            .and_then(|list| list.rows().get(f.selected?))
            .map(|item| item.id.clone());
        let selected = prior
            .as_ref()
            .map(|list| list.selection())
            .unwrap_or_default();
        f.id = next_id;
        f.submit.clear();
        f.lines.clear();
        f.rows.clear();
        f.selected = None;
        f.width = 666.;
        f.sources_scroll = Default::default();
        f.list_scroll = Default::default();
        f.scroll = Default::default();
        f.button(Action::Dialog("recovery-refresh"), "刷新", "refresh");
        self.dialog_task(
            w,
            cx,
            move || {
                deep_extract::recovery_folders().map(|items| RecoveryList::new(items, selected))
            },
            move |v, list, _, cx| {
                let rows = list
                    .rows()
                    .iter()
                    .map(|item| {
                        let state = if item.busy {
                            "正在使用"
                        } else if let Some(session) = item.session {
                            if v.recovery_job(session).is_some() || batch::owns_session(session, cx)
                            {
                                "可继续"
                            } else {
                                "会话中"
                            }
                        } else if item.can_recycle {
                            "可回收"
                        } else {
                            "仅可取回文件"
                        };
                        row_text(item, state)
                    })
                    .collect::<Vec<_>>();
                let f = v.form.as_mut().unwrap();
                f.lines.clear();
                if rows.is_empty() {
                    f.text("没有已登记的恢复目录。");
                    f.button(Action::Dialog("recovery-refresh"), "刷新", "refresh");
                    return;
                }
                let total = totals(list.rows().iter());
                let eligible = list.rows().iter().filter(|v| v.can_recycle).count();
                f.text(format!("{total}    ·    {eligible} 个可回收"));
                f.table(rows);
                f.selected = Some(
                    list.rows()
                        .iter()
                        .position(|it| Some(&it.id) == last.as_ref())
                        .unwrap_or(0),
                );
                if let Some(i) = f.selected {
                    navigation::reveal_index(&f.sources_scroll, i);
                }
                f.shortcuts([
                    (Action::Dialog("open-recovery"), "查看恢复目录", "folder"),
                    (Action::Dialog("recovery-refresh"), "刷新", "refresh"),
                ]);
                f.show_when("active-recovery", |f| {
                    f.button(Action::Dialog("recovery-resume"), "返回继续处理", "forward")
                });
                if list
                    .rows()
                    .iter()
                    .any(|v| !v.can_recycle && !v.busy && v.session.is_none())
                {
                    f.note("旧版或内容已变化的目录只能打开。");
                }
                f.recovery = Some(Box::new(list));
                f.sync_recovery_actions();
            },
        );
    }

    pub(super) fn review_recovery(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.running() > 0 || desktop::batch_resume::running() {
            return Err("请等当前任务结束后再处理恢复目录。".into());
        }
        let list = self
            .form
            .as_ref()
            .and_then(|f| f.recovery.as_ref())
            .ok_or("请刷新恢复目录。")?;
        if list.chosen().len() == 0 {
            return Err("请先勾选可回收的目录。".into());
        }
        let summary = totals(list.chosen());
        let rows = list.chosen().map(|item| row_text(item, "将回收")).collect();
        let mut confirm = self.form(
            FormType::Tool("recycle-recovery"),
            "回收恢复目录",
            "移到回收站",
        );
        confirm.width = 666.;
        confirm.destructive = true;
        confirm.cancel = "返回".into();
        confirm.text(summary);
        confirm.table(rows);
        confirm.selected = Some(0);
        confirm.warn(
            "将把以上目录和其中的全部恢复数据移到回收站。原压缩包会保留，请先另存需要的文件。",
        );
        self.show(confirm, w, cx);
        Ok(())
    }

    pub(super) fn recycle_selected(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if isolated() {
            return Err("隔离测试不执行回收。".into());
        }
        if self.running() > 0 || desktop::batch_resume::running() {
            return Err("请等当前任务结束后再处理恢复目录。".into());
        }
        let f = self
            .form
            .as_ref()
            .filter(|f| matches!(f.kind, FormType::Tool("recycle-recovery")))
            .ok_or("请重新核对恢复目录。")?;
        let list = f
            .parent
            .as_ref()
            .and_then(|p| p.recovery.as_ref())
            .ok_or("请刷新恢复目录。")?;
        let selected = list.selection();
        if selected.is_empty() || selected.len() != f.rows.len() {
            return Err("恢复目录已变化，请重新核对。".into());
        }
        self.commit_dialog(
            w,
            cx,
            move || Ok(deep_extract::recycle_recovery_folders(selected)),
            |v, result, w, cx| {
                v.dismiss(w, cx);
                let message = match result {
                    Ok(n) => format!("已回收 {n} 个恢复目录"),
                    Err(e) => format!("未能确认全部回收，请核对恢复目录。{e}"),
                };
                v.notify(message, cx);
            },
        );
        Ok(())
    }
}
