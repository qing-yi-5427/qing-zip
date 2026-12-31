//! Review in-flight work separately from paused, resumable extraction.
//! The latter can first appear when the last worker returns from cancellation.
use super::*;

impl Work {
    pub(in crate::app) fn confirm_paused_exit(
        &mut self,
        reviewed: &[u64],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ids: Vec<_> = self
            .jobs
            .iter()
            .filter(|job| job.active_session().is_some())
            .map(|job| job.id)
            .collect();
        if ids.is_empty() {
            return false;
        }
        // New attempts get new job IDs even within the same deep session.
        if reviewed == ids {
            return false;
        }
        if self
            .form
            .as_ref()
            .is_some_and(|f| matches!(f.kind, FormType::ExitPaused(_)))
        {
            return true;
        }
        let count = ids.len();
        let mut f = self.form(
            FormType::ExitPaused(ids),
            "深度解压尚未结束",
            "保留恢复目录并退出",
        );
        f.cancel = "返回".into();
        f.destructive = true;
        f.warn(format!(
            "还有 {count} 项深度解压可以继续。退出后，无法再从当前步骤继续解压或重新保存。"
        ));
        f.text("原包、已解压的文件和恢复目录会保留。可在工具箱中查看「恢复目录」。");
        for job in self
            .jobs
            .iter()
            .filter(|job| job.active_session().is_some())
        {
            f.pair("压缩包", caption(&job.path));
            if let Some(path) = job.receipt["recovery_path"]
                .as_str()
                .filter(|p| !p.is_empty())
            {
                f.pair("恢复目录", caption(path));
            }
            if let Some(warning) = job.receipt["recovery_warning"]
                .as_str()
                .filter(|s| !s.is_empty())
            {
                f.warn(format!("恢复记录   ·   {warning}"));
            }
        }
        self.show(f, w, cx);
        true
    }

    /// The worker can publish verified files while the exit prompt is open.
    /// Review those receipts before desktop cleanup releases nested workspaces.
    pub(in crate::app) fn review_stopped_outputs(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ids = std::mem::take(&mut self.closing_jobs);
        let notes: Vec<_> = ids
            .into_iter()
            .filter_map(|id| {
                let job = self.job(id)?;
                let partial = job.progress.partial_output.as_ref()?;
                (partial.retained > 0 || partial.cleanup_incomplete)
                    .then(|| (job.label.clone(), messages::partial_output(partial)))
            })
            .collect();
        if notes.is_empty() {
            return false;
        }

        self.closing = false;
        let mut f = self.form(FormType::ExitOutputs, "退出前请核对输出", "确认退出");
        f.cancel = "返回".into();
        f.destructive = true;
        for (label, note) in notes {
            f.text(label);
            f.warn(note);
        }
        f.text("请在重试前核对目标目录，避免重复写入。");
        self.show(f, w, cx);
        if let Some(deliveries) = &self.deliveries {
            deliveries.set_closing(false);
            if deliveries.pending() {
                self.drain(w, cx);
            }
        }
        true
    }

    pub(crate) fn confirm_exit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self
            .form
            .as_ref()
            .is_some_and(|f| matches!(f.kind, FormType::Exit { .. }))
        {
            return;
        }
        let waiting = self.shell_queue.len();
        let compression = self.waiting_compressions();
        let stopped = self.shell && (waiting > 0 || compression > 0) && self.running() == 0;
        let pending_creation = stopped && compression > 0;
        let accepted = self.deliveries.as_ref().map(instance::Deliveries::accepted);
        let receiving = self.receiving_archives();
        let kind = FormType::Exit {
            accepted,
            receiving,
            jobs: self
                .jobs
                .iter()
                .filter(|j| j.running())
                .map(|j| j.id)
                .collect(),
        };
        let only_opening = receiving
            && waiting == 0
            && compression == 0
            && self.running() == 0
            && !desktop::jobs::running()
            && !desktop::batch_resume::running();
        let mut f = if only_opening && self.shell {
            self.form(kind, "正在接收解压请求", "放弃本次请求并退出")
        } else if only_opening {
            self.form(kind, "还有文件正在打开", "放弃打开并退出")
        } else if pending_creation {
            self.form(kind, "还有压缩请求待确认", "放弃剩余并退出")
        } else if stopped {
            self.form(kind, "解压队列尚未完成", "清空等待项并退出")
        } else {
            self.form(kind, "任务还在运行", "取消任务并退出")
        };
        f.cancel = if pending_creation {
            "返回压缩"
        } else if stopped {
            "返回队列"
        } else {
            "继续运行"
        }
        .into();
        f.destructive = true;
        if compression > 0 {
            f.text(format!(
                "还有 {compression} 份压缩请求等待确认。退出后将放弃未开始的请求，原文件保留。"
            ));
        }
        if waiting > 0 {
            f.text(format!(
                "还有 {waiting} 个压缩包尚未处理。退出后将清空等待项，原包保留。"
            ));
        }
        if receiving && self.shell {
            f.text("退出后将放弃还在接收的快捷解压请求，原包保留。");
        } else if receiving {
            f.text("退出后将放弃还在接收或等待打开的文件，原文件保留。");
        }
        if !stopped && !only_opening {
            f.text("退出前会停止任务并等待安全结束。已经写入的文件可能会保留在目标位置。");
        }
        self.show(f, w, cx);
    }
}
