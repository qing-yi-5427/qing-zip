//! Rebuild retries from the exact failed job. The original source selection
//! survives, but permissions and secrets belong only to the current sheet.
use super::*;

fn revise(ticket: &mut Ticket, dest: String, policy: &str) -> Result<(), String> {
    if !Path::new(&dest).is_absolute() {
        return Err("请选择完整的输出目录。".into());
    }
    ticket.recycle = false;
    let request = &mut ticket.request;
    request.dest = dest;
    request.options.reviewed_conflicts = None;
    request.options.overwrite = if request.require_new_folder {
        "error"
    } else if matches!(policy, "error" | "skip" | "rename" | "overwrite") {
        policy
    } else {
        return Err("请重新选择同名文件处理方式。".into());
    }
    .into();
    Ok(())
}

pub(super) fn fields(f: &mut Form, j: &Job, ticket: &Ticket, cx: &mut App) {
    let request = &ticket.request;
    if j.error == qzip_core::engine::ReviewedInput::STALE {
        f.note("若压缩包正被占用，请在占用程序关闭文件后重试。若内容有变，请重新打开压缩包并选择文件。");
    }
    f.field(
        "dest",
        "重试位置",
        &request.dest,
        "更换输出目录",
        Some(Picker::Destination),
        cx,
    );
    if request.require_new_folder {
        f.note("重新打包必须先解到尚不存在的新目录，原包和已有文件都会保留。");
        return;
    }
    if volumes::needs_volume(j) {
        return;
    }
    f.choice(
        "overwrite",
        "同名文件",
        extract::policies(),
        request.options.overwrite.clone(),
    );
    if !qzip_core::engine_password::password_error(&j.error) {
        f.check("retry-locked", "需要解压密码", false);
        f.show_when("retry-locked", |f| {
            f.password(String::new(), false, cx);
            f.check("remember-password", "成功解压后保存使用过的密码", false);
        });
        f.button(Action::Dialog("conflicts"), "核对同名文件", "info");
    }
    f.note("仅应用于本次重试。替换前将重新核对，原包保留。");
}

impl Work {
    pub(in crate::app::forms) fn retry_ticket(
        &self,
        id: u64,
        cx: &App,
    ) -> Result<(Ticket, Intent), String> {
        let job = self.job(id).ok_or("任务已失效。")?;
        let (mut ticket, intent) = job.retry.clone().ok_or("请重新选择文件和操作。")?;
        ticket.recycle = false;
        if ticket.request.operation == "extract" {
            let f = self
                .form
                .as_ref()
                .filter(|f| matches!(f.kind,FormType::Job(active) if active==id))
                .ok_or("请打开本项任务详情。")?;
            let policy = if volumes::needs_volume(job) {
                // No overwrite picker is shown when the volumes are missing.
                dispatch::volumes::retry_policy(&ticket)
            } else {
                f.get("overwrite")
            };
            revise(&mut ticket, f.path("dest", cx)?, policy)?;
            if f.checked("retry-locked") {
                ticket.request.options.password = Some(f.credential(cx).ok_or("请输入解压密码。")?);
                ticket.remember = f.checked("remember-password");
            }
        }
        Ok((ticket, intent))
    }

    pub(super) fn launch_retry(
        &mut self,
        id: u64,
        ticket: Ticket,
        intent: Intent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let req = &ticket.request;
        // A history entry is never permission to launch an executable.
        if req.operation == "external-edit" || matches!(intent, Intent::External) {
            self.prompt_external_retry(id, w, cx);
            return Ok(());
        }
        if req.operation == "extract" && !req.require_new_folder {
            let (error, original) = self
                .job(id)
                .and_then(|job| {
                    job.retry
                        .as_ref()
                        .map(|(original, _)| (&job.error, &original.request))
                })
                .ok_or("重试请求已失效。")?;
            let message = error.to_ascii_lowercase();
            let prior_review = self
                .form
                .as_ref()
                .is_some_and(|f| f.checked("reviewed-conflicts"));
            if req.options.overwrite == "overwrite"
                || req.dest != original.dest
                || req.options.overwrite != original.options.overwrite
                || prior_review
                || ["exists", "conflict", "同名", "已存在"]
                    .iter()
                    .any(|s| message.contains(s))
            {
                return self.review_ticket_conflicts(ticket, intent, true, w, cx);
            }
        }
        if matches!(req.operation.as_str(), "extract" | "deep-extract") {
            self.commit_extraction(ticket, intent, w, cx);
        } else {
            self.done(w, cx);
            self.start(ticket, intent, w, cx);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Ticket, request, revise};
    #[test]
    fn repack_retry_only_accepts_a_new_directory_and_the_stop_policy() {
        for policy in ["", "error", "rename", "skip", "overwrite"] {
            let mut ticket = Ticket::from(request("extract", "input.7z"));
            ticket.request.require_new_folder = true;
            ticket.request.options.reviewed_archive = Some("source".into());
            ticket.request.options.reviewed_conflicts = Some("old".into());
            ticket.recycle = true;
            revise(&mut ticket, r"C:\new folder".into(), policy).unwrap();
            assert!(ticket.request.require_new_folder);
            assert_eq!(ticket.request.options.overwrite, "error");
            assert_eq!(
                ticket.request.options.reviewed_archive.as_deref(),
                Some("source")
            );
            assert!(ticket.request.options.reviewed_conflicts.is_none() && !ticket.recycle);
        }
    }
    #[test]
    fn a_new_retry_destination_cannot_inherit_approval() {
        let mut ticket = Ticket::from(request("extract", "input.zip"));
        ticket.request.options.selected = vec!["keep".into()];
        ticket.request.options.reviewed_conflicts = Some("old".into());
        assert!(revise(&mut ticket, "relative".into(), "error").is_err());
        assert!(revise(&mut ticket, r"C:\target".into(), "unknown").is_err());
        revise(&mut ticket, r"C:\new".into(), "overwrite").unwrap();
        assert_eq!(ticket.request.options.selected, ["keep"]);
        assert_eq!(ticket.request.options.overwrite, "overwrite");
        assert!(ticket.request.options.reviewed_conflicts.is_none() && !ticket.recycle);
    }
}
