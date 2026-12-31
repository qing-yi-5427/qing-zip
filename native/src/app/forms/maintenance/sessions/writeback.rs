//! Saving the selected document is independent of closing tabs. A later
//! editor write must survive even if it arrives after archive publication.
use super::*;
use crate::app::sessions::EditorSave;

impl Work {
    pub(super) fn confirm_editor_save(
        &mut self,
        record: Value,
        review: nested::WritebackReview,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut f = self.form(
            FormType::Maintenance("session-write"),
            "确认写回",
            "写回原包",
        );
        f.pair(
            "文件",
            caption(record["member"].as_str().unwrap_or_default()),
        );
        f.pair(
            "所在压缩包",
            caption(record["origin"].as_str().unwrap_or_default()),
        );
        if record["conflict"] == true {
            f.warn("父包或包内文件已变化。建议先返回并另存副本。");
        }
        if review.nested_parent {
            f.text("编辑器已保存到磁盘的内容将逐层写回到最外层原包。之后的修改不会自动写回。");
        } else {
            f.text("仅写回编辑器已保存到磁盘的内容。之后的修改不会自动写回。");
        }
        f.writeback_scope(&review);
        f.ticket = Some(Box::new(Ticket::writeback(
            record["path"].as_str().unwrap_or_default(),
            true,
            Arc::new(review),
        )));
        f.check("finish-editor", "写回后结束本次编辑", false);
        f.note("不勾选可继续编辑。结束前会再次核对文件，结束后仍会保留副本。");
        f.data = record;
        self.show(f, w, cx);
    }

    pub(super) fn submit_editor_save(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.session_flow.close.is_some() || self.session_flow.editor.is_some() {
            return Err("请先完成当前的写回或关闭操作。".into());
        }
        let f = self.form.as_ref().ok_or("请重新打开编辑会话。")?;
        let record = &f.data;
        if record["external"] != true {
            return Err("请选择外部编辑会话。".into());
        }
        let id = record["id"].as_u64().ok_or("会话已结束。")?;
        let path = record["path"]
            .as_str()
            .ok_or("工作副本不存在。")?
            .to_owned();
        let member = caption(record["member"].as_str().ok_or("请选择要写回的文件。")?);
        let finish = f.checked("finish-editor");
        let ticket = f
            .ticket
            .as_deref()
            .filter(|t| t.request.path == path)
            .ok_or("写回确认已过期，请重新核对。")?
            .clone();
        let previous = self.jobs.last().map(|job| job.id);
        self.done(w, cx);
        self.start(ticket, Intent::Saved, w, cx);
        // Admission can fail synchronously without installing a job. An
        // earlier job for this same copy must never inherit this decision.
        if let Some(job) = self.jobs.last()
            && Some(job.id) != previous
            && job.running()
            && job.operation == "external-save"
            && job.path == path
        {
            self.session_flow.editor = Some(EditorSave::new(job.id, id, member, finish));
        }
        Ok(())
    }

    pub(in crate::app) fn complete_editor_save(
        &mut self,
        save: EditorSave,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !save.finish() {
            self.announce(save.status(), cx);
            return;
        }

        let mut f = self.form(FormType::Message, save.status(), "");
        f.pair("文件", save.member);
        self.show(f, w, cx);
        let id = save.session;
        self.commit_dialog(
            w,
            cx,
            // Never discard a change that occurred during or after saving.
            move || Ok(nested::finish_external_edit(id, false)),
            move |v, result, _, _| {
                if result.is_ok() {
                    v.clear_session_retries(&[id]);
                }
                let Some(f) = &mut v.form else { return };
                match result {
                    Ok(retained) => {
                        f.text("本次编辑已结束。之后再编辑此副本不会写回原包。");
                        if let Some(path) = retained {
                            f.pair("保留的副本", caption(&path));
                        }
                        f.button(Action::Copies, "查找已保留的编辑副本", "history");
                    }
                    Err(error) => {
                        f.warn("未能结束编辑。请核对工作副本，需要时另存。");
                        f.text(messages::diagnostic(&error));
                        f.button(Action::Sessions, "编辑中的文件", "edit");
                    }
                }
            },
        );
    }
}
