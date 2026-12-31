use super::*;
use desktop::nested;

mod chain;
mod external;
mod writeback;

fn session_status(s: &nested::Summary) -> &'static str {
    let item = &s.item;
    if item.conflict {
        "父包已变化"
    } else if item.external {
        match (s.editor_state.as_deref(), s.launcher_exited) {
            (Some("running"), false) => "编辑器运行中",
            (Some("running"), true) => "已转交子进程",
            (_, true) => "启动进程已退出，可能仍在编辑",
            _ => "可能已转交其他窗口",
        }
    } else if item.dirty {
        "待写回"
    } else if item.held {
        "文件管理窗口正在使用"
    } else {
        "内层压缩包"
    }
}

impl Form {
    pub(super) fn nested_writeback_summary(&mut self, review: &nested::WritebackReview) {
        self.pair("文件", caption(&review.member));
        self.pair("所在压缩包", caption(&review.origin));
        self.text("改动将逐层写回最外层原包。遇到冲突会停止并保留工作副本。");
        self.writeback_scope(review);
    }

    fn writeback_scope(&mut self, review: &nested::WritebackReview) {
        if review.additional.is_empty() {
            return;
        }
        self.destructive = true;
        self.warn("下列改动也会写回。若只保留当前文件，请返回并另存副本。");
        self.table_with(
            review
                .additional
                .iter()
                .map(|(name, parent)| (caption(name), caption(parent)))
                .collect(),
            RowText::Location,
        );
    }
}

fn session_list(f: &mut Form, views: Vec<nested::Summary>) {
    if views.is_empty() {
        f.text("当前没有打开的工作副本。");
    } else {
        let mut rows = Vec::with_capacity(views.len());
        let mut records = Vec::with_capacity(views.len());
        let mut external = false;
        let mut nested = false;
        // The action which opened this sheet usually just created a new copy.
        // Make it the first selection, even with several older tabs open.
        for view in views.into_iter().rev() {
            let item = &view.item;
            external |= item.external;
            nested |= !item.external;
            rows.push((
                format!("{}   ·   {}", session_status(&view), caption(&item.member)),
                caption(&view.origin),
            ));
            records.push(serde_json::json!({
                "id": item.id, "path": item.path, "member": item.member,
                "origin": view.origin, "external": item.external,
                "conflict": item.conflict,
            }));
        }
        f.data = Value::Array(records);
        f.table_with(rows, RowText::Location);
        f.selected = Some(0);
        f.shortcuts([
            (Action::Dialog("session-save"), "保存到外层", "save"),
            (Action::Dialog("session-copy"), "另存副本", "copy"),
            (Action::Dialog("session-check"), "检查更改", "refresh"),
        ]);
        let mut actions = Vec::with_capacity(3);
        if nested {
            actions.push((Action::Dialog("session-edit"), "切换到内层", "archive"));
        }
        actions.push((Action::Dialog("session-close"), "关闭已保存", "close"));
        actions.push((Action::Dialog("session-discard"), "结束且不写回…", ""));
        f.shortcuts(actions);
        if external {
            f.note("外部程序可能将文件交给其他窗口。请先保存并关闭文档，再确认是否写回。");
        }
    }
    f.button(Action::Copies, "查找已保留的编辑副本", "history");
}

impl Work {
    pub(crate) fn sessions(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let f = self.form(FormType::Message, "编辑中的文件", "");
        self.show(f, w, cx);
        self.dialog_task(w, cx, nested::summaries, |v, views, _, _| {
            if let Some(f) = v.form.as_mut() {
                session_list(f, views);
            }
        });
    }

    pub(in crate::app::forms) fn member_action(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if key.starts_with("preview-") || matches!(key, "original" | "copy-preview") {
            if key == "preview-extract" {
                return self.preview_selected(w, cx);
            }
            return self.change_image(key, w, cx);
        }
        if matches!(key, "session-chain-discard" | "session-chain-copy") {
            return self.chain_action(key, w, cx);
        }
        if matches!(key, "session-save" | "session-close" | "session-discard")
            && (self.session_flow.editor.is_some() || self.session_flow.close.is_some())
        {
            return Err("请先完成当前的写回或关闭操作。".into());
        }
        let f = self.form.as_ref().ok_or("会话窗口已关闭。")?;
        let selected = f.index()?;
        let record = &f.data[selected];
        let id = record["id"].as_u64().ok_or("会话已结束。")?;
        let path = record["path"]
            .as_str()
            .ok_or("工作副本不存在。")?
            .to_owned();
        let external = record["external"] == true;
        let member = record["member"].as_str().unwrap_or_default().to_owned();
        match key {
            "session-edit" => {
                if external {
                    return Err("外部文档请在原编辑器中切换。".into());
                }
                if let Some(tab) = self
                    .tabs
                    .iter()
                    .find(|t| t.nested.as_ref().is_some_and(|(n, _)| *n == id))
                {
                    let tab_id = tab.id;
                    self.done(w, cx);
                    self.activate(tab_id, w, cx);
                } else {
                    nested::claim_reopened(id, &path)?;
                    self.done(w, cx);
                    self.start(
                        Ticket::listing(&path, None, None, false),
                        Intent::Browse(jobs::Opening {
                            nested: Some((id, member)),
                            ..Default::default()
                        }),
                        w,
                        cx,
                    );
                }
            }
            "session-copy" => self.save_session_copy(id, path, member, w, cx),
            "session-check" => {
                self.dialog_task(
                    w,
                    cx,
                    move || {
                        let changed = if external {
                            Some(nested::inspect_external_edit(id)?)
                        } else {
                            None
                        };
                        let summary = nested::summaries()?
                            .into_iter()
                            .find(|s| s.item.id == id)
                            .ok_or("会话已结束。")?;
                        Ok((summary, changed))
                    },
                    move |v, (summary, changed), _, _| {
                        let status = if summary.item.conflict {
                            "父包已变化"
                        } else if changed.unwrap_or(summary.item.dirty) {
                            "待写回"
                        } else {
                            "已核对，无更改"
                        };
                        if let Some(f) = v.form.as_mut()
                            && f.data[selected]["id"] == id
                            && let Some(row) = f.rows.get_mut(selected)
                        {
                            f.data[selected]["conflict"] = Value::Bool(summary.item.conflict);
                            row.0 = format!("{status}   ·   {}", caption(&summary.item.member));
                        }
                    },
                );
            }
            "session-save" if external => {
                let review = nested::review_writeback(id, &path)?;
                self.confirm_editor_save(record.clone(), review, w, cx);
            }
            "session-save" => {
                let review = Arc::new(nested::review_writeback(id, &path)?);
                let ticket = Ticket::writeback(&path, false, review.clone());
                let mut confirm = self.form(
                    FormType::Confirm(Box::new((ticket, Intent::Saved))),
                    "确认写回",
                    "写回原包",
                );
                confirm.nested_writeback_summary(&review);
                self.show(confirm, w, cx);
            }
            "session-close" | "session-discard" => {
                let discard = key == "session-discard";
                let record = record.clone();
                let mut confirm = self.form(
                    FormType::Maintenance("session-close"),
                    if discard {
                        "结束且不写回？"
                    } else {
                        "关闭工作副本"
                    },
                    "结束会话",
                );
                confirm.destructive = discard;
                confirm.flags.insert("discard", discard);
                confirm.pair("文件", caption(&member));
                confirm.pair(
                    "所在压缩包",
                    caption(record["origin"].as_str().unwrap_or_default()),
                );
                confirm.data = record;
                if external {
                    confirm.text("结束后仍会保留外部编辑副本。再次编辑此副本不会更新原包。");
                } else if discard {
                    confirm.warn("内层压缩包中未写回的修改将丢失。请先另存需要的内容。");
                } else {
                    confirm.note("如果仍有未保存内容，关闭操作会停止。");
                }
                self.show(confirm, w, cx);
            }
            _ => return Err("未知编辑操作。".into()),
        }
        Ok(())
    }
    pub(super) fn session_submit(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if matches!(key, "session-chain" | "session-chain-discard") {
            return self.chain_submit(key, w, cx);
        }
        if key == "session-launch" {
            self.launch_editor(w, cx)?;
        } else if key == "session-write" {
            self.submit_editor_save(w, cx)?;
        } else {
            let f = self.form.as_ref().ok_or("会话窗口已关闭。")?;
            let id = f.data["id"].as_u64().ok_or("会话已过期。")?;
            let external = f.data["external"] == true;
            let discard = f.checked("discard");
            self.commit_dialog(
                w,
                cx,
                move || {
                    if external {
                        nested::finish_external_edit(id, discard)
                    } else {
                        nested::close_nested(vec![id], discard).map(|_| None)
                    }
                },
                move |v, retained, w, cx| {
                    v.done(w, cx);
                    v.clear_session_retries(&[id]);
                    if let Some(tab) = v
                        .tabs
                        .iter()
                        .find(|t| t.nested.as_ref().is_some_and(|(n, _)| *n == id))
                    {
                        v.remove_tab(tab.id, w, cx);
                    }
                    if let Some(path) = retained {
                        v.notify(format!("编辑已结束，副本已保留在 {}", caption(&path)), cx);
                    } else {
                        v.notify("已结束编辑", cx);
                    }
                },
            );
        }
        Ok(())
    }
}
