use super::*;

/// The sheet and the worker share the same immutable selection and policy.
/// Do not reconstruct consent from the active pane when the button fires.
#[derive(Clone)]
pub(super) struct Proposal {
    pub index: usize,
    pub epochs: [u64; 2],
    pub source: Place,
    pub target: Place,
    pub action: &'static str,
    pub moving: bool,
    pub policy: &'static str,
    pub reviewed: Option<Arc<file_workspace::ReviewedTargets>>,
    pub inputs: Option<Arc<file_workspace::ReviewedSelection>>,
}

impl Proposal {
    // Use logical addresses, never the private path of a nested working copy.
    pub(super) fn description(&self) -> Vec<String> {
        let mut lines = vec![
            format!("来源  {}", caption(&self.source.address())),
            format!("目标  {}", caption(&self.target.address())),
            format!(
                "共 {} 项，同名时{}",
                self.source.selected_count(),
                conflict_label(self.policy)
            ),
        ];
        if let Some(name) = self.source.single_selection_name() {
            lines.push(format!("项目  {}", caption(name)));
        }
        lines
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Stage {
    Direct,
    Review,
    Confirmed,
}

enum Prepared {
    Confirm(Box<Proposal>),
    Submit(Box<Request>, String),
}

pub(super) fn conflict_label(policy: &str) -> &'static str {
    match policy {
        "overwrite" => "替换",
        "rename" => "保留两份",
        "skip" => "跳过",
        _ => "停止并提示",
    }
}

impl Files {
    pub(super) fn target_directory(&self, source: usize) -> String {
        [1 - source, source]
            .into_iter()
            .find_map(|i| {
                self.panes[i]
                    .ready()
                    .ok()?
                    .local()
                    .map(LocalBrowser::path)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("")
            .to_owned()
    }

    pub(super) fn proposal(&self, moving: bool) -> Result<Box<Proposal>, String> {
        let i = self.active;
        let source = self.panes[i].ready()?.clone();
        let target = self.panes[1 - i].ready()?.clone();
        let policy = self.overwrite;
        let action = match workspace::transfer_operation(
            source.endpoint(),
            target.endpoint(),
            moving,
            policy,
        ) {
            Ok("archive-copy") => "复制压缩包内容",
            Ok("archive-export") => "解压到另一侧",
            Ok("archive-add") => "添加到压缩包",
            Ok("archive-move") => "移动到压缩包",
            Ok("fs-move") => "移动文件",
            Ok("fs-copy") => "复制文件",
            Ok(_) => return Err("未知的文件操作，请重新选择。".into()),
            Err(e) => return Err(e),
        };
        Ok(Box::new(Proposal {
            index: i,
            epochs: self
                .panes
                .each_ref()
                .map(|p| p.epoch.load(Ordering::Acquire)),
            source,
            target,
            action,
            moving,
            policy,
            reviewed: None,
            inputs: None,
        }))
    }

    pub(super) fn current_transfer(
        &self,
        index: usize,
        epochs: [u64; 2],
        policy: &str,
    ) -> Result<(), String> {
        for (pane, epoch) in self.panes.iter().zip(epochs) {
            pane.ready()?;
            if !pane.matches(epoch) || self.active != index || self.overwrite != policy {
                return Err("来源、目标或同名处理方式已改变，请重新选择。".into());
            }
        }
        Ok(())
    }

    pub(super) fn transfer(
        &mut self,
        moving: bool,
        confirmed: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plan = if confirmed {
            let Some(Sheet::Confirm(plan)) = self.form.as_ref().map(|f| &f.sheet) else {
                return;
            };
            if plan.moving != moving {
                return;
            }
            if let Err(reason) = self.current_transfer(plan.index, plan.epochs, plan.policy) {
                return self.error(reason, cx);
            }
            plan.clone()
        } else {
            match self.proposal(moving) {
                Ok(plan) => plan,
                Err(e) => return self.error(e, cx),
            }
        };
        let stage = if confirmed {
            Stage::Confirmed
        } else if moving || plan.policy == "overwrite" {
            Stage::Review
        } else {
            Stage::Direct
        };
        self.prepare_transfer(plan, stage, w, cx);
    }

    pub(super) fn prepare_transfer(
        &mut self,
        mut plan: Box<Proposal>,
        stage: Stage,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let moving = plan.moving;
        let (i, epochs, action, policy) = (plan.index, plan.epochs, plan.action, plan.policy);
        let confirmed = stage == Stage::Confirmed;
        let inspect = stage == Stage::Review;
        let replacements = policy == "overwrite" && plan.target.local().is_some();
        if inspect && !replacements && plan.source.local().is_none() {
            self.show(Sheet::Confirm(plan), vec![], w, cx);
            return;
        }
        let edited = plan.target.archive().map(|a| a.path.clone());
        let preserve = preferences::add_preserve(cx);
        // Cloning a place shares its index and selection. Materializing a
        // large source list and checking every archive path happen off-thread.
        w.focus(&self.focus);
        let control = Control::default();
        let label = if inspect && replacements {
            "正在检查同名目标…"
        } else if inspect {
            "正在核对所选来源…"
        } else if confirmed {
            "正在核对来源和目标…"
        } else {
            "正在准备所选项目…"
        };
        let job = Running::metadata(label, control.clone());
        let id = job.id;
        self.running = Some(job);
        self.background(
            w,
            cx,
            move || {
                if inspect {
                    if let Some(local) = plan.source.local() {
                        plan.inputs = Some(Arc::new(file_workspace::ReviewedSelection::capture(
                            &local.selected_paths(),
                            || control.cancelling(),
                        )?));
                    }
                    if replacements {
                        plan.reviewed = Some(workspace::review_replacements(
                            plan.source.endpoint(),
                            plan.target.endpoint(),
                            moving,
                            || control.cancelling(),
                        )?);
                    }
                    return Ok(Prepared::Confirm(plan));
                }
                if confirmed && plan.source.local().is_some() && plan.inputs.is_none() {
                    return Err("无法核对所选来源，请重新确认。".into());
                }
                let description = plan.description().join("\n");
                workspace::prepare_transfer(
                    plan.source.endpoint(),
                    plan.target.endpoint(),
                    moving,
                    policy,
                    preserve,
                    plan.reviewed.take(),
                    || control.cancelling(),
                )
                .map(|mut request| {
                    request.options.reviewed_local_inputs = plan.inputs;
                    Prepared::Submit(Box::new(request), description)
                })
            },
            move |v, result, w, cx| {
                let Some(preparing) = Running::finish(&mut v.running, id) else {
                    cx.background_executor()
                        .spawn(async move { drop(result) })
                        .detach();
                    return;
                };
                if confirmed {
                    v.dismiss(w, cx);
                }
                if preparing.control.cancelling() {
                    cx.background_executor()
                        .spawn(async move { drop(result) })
                        .detach();
                    return v.message("已取消准备，未执行文件操作。", false, cx);
                }
                if let Err(msg) = v.current_transfer(i, epochs, policy) {
                    cx.background_executor()
                        .spawn(async move { drop(result) })
                        .detach();
                    return v.error(msg, cx);
                }
                let (request, description) = match result {
                    Ok(Prepared::Confirm(plan)) => {
                        return v.show(Sheet::Confirm(plan), vec![], w, cx);
                    }
                    Ok(Prepared::Submit(request, description)) => (*request, description),
                    Err(e) => return v.error(e, cx),
                };
                v.start(
                    request,
                    Intent::Transfer {
                        source: i,
                        description,
                        moving,
                        edited,
                    },
                    action,
                    w,
                    cx,
                );
            },
        );
        cx.notify();
    }
}
