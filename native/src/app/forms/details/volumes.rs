use super::*;

fn volume(signal: &str) -> bool {
    let signal = signal.to_ascii_lowercase();
    [
        "open the first archive volume",
        "missing archive volume",
        "archive volumes may be incomplete",
        "missing a required volume",
        "分卷不完整",
        "分卷可能不完整",
        "缺少必要分卷",
        "请打开第一卷",
    ]
    .iter()
    .any(|s| signal.contains(s))
}

pub(super) fn needs_volume(job: &Job) -> bool {
    job.status == "失败"
        && volume(&job.error)
        && matches!(
            &job.retry,
            Some((
                _,
                Intent::Extract { .. } | Intent::Normal | Intent::Details | Intent::Recheck(_)
            )) | Some((
                _,
                Intent::Browse(jobs::Opening {
                    nested: None,
                    refresh: None,
                    ..
                })
            ))
        )
        && matches!(job.operation.as_str(), "list" | "test" | "extract")
}

pub(super) fn offer_recovery(f: &mut Form, job: &Job) {
    if !matches!(job.recovery_source, jobs::RecoverySource::Archive)
        || !matches!(job.operation.as_str(), "list" | "test" | "extract")
        || job.status != "失败"
        || qzip_core::engine_password::password_error(&job.error)
        || messages::environment_hint(&job.error).is_some()
    {
        return;
    }
    let text = job.error.to_ascii_lowercase();
    if [
        "duplicate or case-colliding",
        "zip member name conflicts",
        "无法安全保存",
        "同一个文件",
        "同名条目",
        "上限",
        "权限",
        "压缩包已变化",
        "unsafe archive path",
        "destination conflict",
        "access is denied",
        "destination exists",
        "output exists",
        "input missing:",
        "not enough space",
    ]
    .iter()
    .any(|s| text.contains(s))
    {
        return;
    }
    let ext = Path::new(&job.path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "zip" | "zipx") && !volume(&text) {
        f.button(Action::Dialog("repair-job"), "修复 ZIP…", "repair");
    }
    if matches!(ext.as_str(), "rar" | "rev")
        || (ext.starts_with('r') && ext.len() == 3 && ext[1..].bytes().all(|v| v.is_ascii_digit()))
    {
        f.button(Action::Dialog("rar-job"), "恢复 RAR…", "repair");
    }
}

impl Work {
    pub(super) fn volume_sheet(
        &mut self,
        ticket: Ticket,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        // retry_ticket already validated the edited destination and policy.
        let request = &ticket.request;
        let name = dispatch::volumes::first_file(leaf(&request.path));
        let mut f = self.form(
            FormType::Volume,
            "补齐分卷",
            if request.operation == "list" {
                "打开首卷"
            } else {
                "重新检查"
            },
        );
        f.pair("入口文件", caption(&name));
        f.field(
            "volumes",
            "分卷文件夹",
            parent(&request.path),
            "将整组分卷放在同一文件夹",
            Some(Picker::Volumes),
            cx,
        );
        f.focus = Some("volumes");
        if request.operation == "extract" {
            f.note("重新检查文件清单和原选区。确认新位置后再解压，保留所有原包。");
            f.password(String::new(), false, cx);
        }
        f.ticket = Some(Box::new(ticket));
        self.show(f, w, cx);
        Ok(())
    }

    pub(in crate::app::forms) fn review_volumes(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_mut().ok_or("请重新打开任务。")?;
        let mut ticket = f.ticket.as_deref().ok_or("找不到分卷任务。")?.clone();
        let req = &mut ticket.request;
        let folder = f.path("volumes", cx)?;
        if !Path::new(&folder).is_absolute() {
            return Err("请选择分卷文件夹。".into());
        }
        req.path = Path::new(&folder)
            .join(dispatch::volumes::first_file(leaf(&req.path)))
            .to_str()
            .ok_or("目录名无效。")?
            .into();
        ticket.recycle = false;
        if req.operation != "extract" {
            let opening = req.operation == "list";
            let path = std::mem::take(&mut req.path);
            self.dialog_task(
                w,
                cx,
                move || desktop::instance::canonical_archive_path(path),
                move |v, path, w, cx| {
                    v.done(w, cx);
                    if opening {
                        let cp = ticket.request.options.codepage;
                        v.start(
                            Ticket::listing(&path, None, cp, false),
                            Intent::Browse(jobs::Opening {
                                codepage: cp,
                                ..Default::default()
                            }),
                            w,
                            cx,
                        );
                    } else {
                        ticket.request.path = path;
                        ticket.request.options.reviewed_archive = None;
                        v.start(ticket, Intent::Details, w, cx);
                    }
                },
            );
            return Ok(());
        }
        req.options.password = f.credential(cx);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if let Some(old) = f.cancel_task.replace(stop.clone()) {
            old.store(true, Ordering::Release);
        }
        self.dialog_task(
            w,
            cx,
            move || {
                dispatch::volumes::review(ticket, stop)
                    .map_err(|e| messages::guidance(&e).unwrap_or_else(|| messages::diagnostic(&e)))
            },
            |v, (ticket, target), w, cx| {
                let path = caption(&ticket.request.path);
                let count = ticket.request.options.selected.len();
                let policy = extract::policies()
                    .into_iter()
                    .find(|(key, _)| key == &ticket.request.options.overwrite);
                let mut f = v.form(
                    FormType::Confirm(Box::new((
                        ticket,
                        Intent::Extract {
                            open: false,
                            close: false,
                        },
                    ))),
                    "已重新核对分卷",
                    "开始解压",
                );
                f.pair("压缩包", path);
                f.pair(
                    "解压范围",
                    if count > 0 {
                        format!("原选区中的 {count} 项")
                    } else {
                        "整个压缩包".into()
                    },
                );
                f.pair("预计位置", caption(&target));
                if let Some((_, label)) = policy {
                    f.pair("同名文件", label);
                }
                f.note("保留所有原包，写入前将再次核对版本。");
                v.show(f, w, cx);
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::volume;
    #[test]
    fn unrelated_conflicts_do_not_offer_volume_repair() {
        assert!(volume("Error: missing archive volume: sample.003"));
        assert!(volume("RAR archive is missing a required volume"));
        assert!(!volume("destination conflict: sample.003"));
    }
}
