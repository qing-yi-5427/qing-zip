//! One decision per external document, followed by a review of the remaining
//! inner archives. No destructive choice is inherited by a later prompt.
use super::*;
use crate::app::sessions::ClosePhase;

impl Work {
    pub(in crate::app) fn review_session_close(
        &mut self,
        finish_editor: Option<(u64, bool)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = &mut self.session_flow.close else {
            return;
        };
        let request = state.request.clone();
        state.phase = ClosePhase::Reviewing;
        state.plan = None;
        let f = self.form(FormType::Maintenance("session-chain"), "检查工作副本", "");
        self.show(f, w, cx);
        self.commit_dialog(
            w,
            cx,
            move || {
                if let Some((id, discard)) = finish_editor {
                    nested::finish_external_edit(id, discard)?;
                }
                let plan = nested::plan_close(&request.tabs, request.keep, request.exit)?;
                if plan.next().is_none() && !plan.sessions.is_empty() {
                    nested::close_nested(plan.ids(), false)?;
                }
                Ok(plan)
            },
            Self::show_session_close,
        );
    }

    fn show_session_close(
        &mut self,
        plan: nested::ClosePlan,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.done(w, cx);
        let Some(next) = plan.next() else {
            self.complete_session_close(plan, w, cx);
            return;
        };
        let item = &next.item;
        let mut f = self.form(
            FormType::Maintenance("session-chain"),
            if item.external {
                "结束外部编辑前"
            } else {
                "保存内层更改？"
            },
            if item.external {
                "写回并继续"
            } else {
                "保存并继续"
            },
        );
        f.cancel = "取消关闭".into();
        f.pair("文件", caption(&item.member));
        f.pair("所在压缩包", caption(&next.origin));
        if item.external {
            f.pair("编辑状态", session_status(next));
            f.text("请先在编辑器中保存并关闭文档。当前磁盘上的内容会逐层写回到最外层原包。之后的修改不会自动更新原包。");
            f.note("结束编辑后会保留副本。可在“编辑中的文件”找回。");
        } else {
            let count = plan.sessions.iter().filter(|s| s.item.dirty).count();
            if count > 1 {
                f.pair("关闭前待处理", format!("{count} 个内层压缩包"));
            }
            f.text("从此副本逐层写回到最外层原包，包含沿途已修改的内容。遇到冲突会停止关闭并保留待处理的副本。");
        }
        if let Some(review) = &plan.review {
            f.writeback_scope(review);
        }
        if item.conflict {
            f.warn("父包已变化，建议先另存副本。");
        }
        f.shortcuts([
            (Action::Dialog("session-chain-copy"), "另存副本", "copy"),
            (
                Action::Dialog("session-chain-discard"),
                if item.external {
                    "结束且不写回…"
                } else {
                    "放弃更改…"
                },
                "",
            ),
        ]);
        let Some(state) = &mut self.session_flow.close else {
            return;
        };
        state.phase = ClosePhase::Asking;
        state.plan = Some(plan);
        self.show(f, w, cx);
    }

    fn session_close_plan(&self) -> Result<&nested::ClosePlan, String> {
        self.session_flow
            .close
            .as_ref()
            .filter(|s| matches!(s.phase, ClosePhase::Asking))
            .and_then(|s| s.plan.as_ref())
            .ok_or_else(|| "关闭请求已过期，请重新选择。".into())
    }

    pub(super) fn chain_action(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let plan = self.session_close_plan()?;
        let next = plan.next().ok_or("没有待处理的工作副本。")?;
        if key == "session-chain-copy" {
            self.save_session_copy(
                next.item.id,
                next.item.path.clone(),
                next.item.member.clone(),
                w,
                cx,
            );
            return Ok(());
        }
        let external = next.item.external;
        let rows: Vec<_> = plan
            .sessions
            .iter()
            .filter(|s| {
                if external {
                    s.item.id == next.item.id
                } else {
                    s.item.dirty
                }
            })
            .map(|s| (caption(&s.item.member), caption(&s.origin)))
            .collect();
        let mut f = self.form(
            FormType::Maintenance("session-chain-discard"),
            if external {
                "结束编辑且不写回？"
            } else {
                "放弃所列更改？"
            },
            if external {
                "结束编辑"
            } else {
                "放弃更改并关闭"
            },
        );
        f.cancel = "取消关闭".into();
        f.destructive = true;
        f.table(rows);
        if external {
            f.warn("保留此文件的编辑副本，不再写回原包。其他编辑会话仍需单独处理。");
        } else {
            f.warn("所列副本的未写回内容将丢失。此前已保存到原包的更改会保留。");
        }
        self.done(w, cx);
        self.show(f, w, cx);
        Ok(())
    }

    pub(super) fn chain_submit(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let plan = self.session_close_plan()?;
        let item = &plan.next().ok_or("没有待处理的工作副本。")?.item;
        let editor = item.external.then_some(item.id);
        if key == "session-chain" {
            let path = item.path.clone();
            let review = plan.review.clone().ok_or("请重新核对写回范围。")?;
            let ticket = Ticket::writeback(&path, item.external, review);
            let state = self.session_flow.close.as_mut().ok_or("关闭请求已过期。")?;
            state.phase = ClosePhase::Saving {
                path: path.clone(),
                editor,
            };
            self.done(w, cx);
            self.start(ticket, Intent::Saved, w, cx);
        } else if let Some(id) = editor {
            self.done(w, cx);
            self.review_session_close(Some((id, true)), w, cx);
        } else {
            let plan = plan.clone();
            self.commit_dialog(
                w,
                cx,
                move || {
                    nested::close_nested(plan.ids(), true)?;
                    Ok(plan)
                },
                |v, plan, w, cx| {
                    v.done(w, cx);
                    v.complete_session_close(plan, w, cx);
                },
            );
        }
        Ok(())
    }
}
