use super::*;
use qzip_core::engine::UpdateMode;
mod addition;
mod changes;
mod columns;
mod encoding;
mod members;
mod paths;
pub(super) mod preview;
mod properties;
mod sessions;

pub(super) fn name_encodings(default_label: &str) -> Options {
    options(&[
        ("auto", default_label),
        ("65001", "UTF-8"),
        ("936", "简体中文 GBK"),
        ("950", "繁体中文 Big5"),
        ("949", "韩文"),
        ("932", "日文 Shift-JIS"),
        ("437", "OEM US"),
        ("866", "俄文 OEM"),
    ])
}

fn page_number(s: &str) -> Option<u32> {
    s.parse().ok()
}

impl Work {
    fn reviewed(&self, op: &str) -> Result<Request, String> {
        let t = self.tab().ok_or("请先打开压缩包。")?;
        let mut r = request(op, &t.path);
        r.options = t.review()?;
        Ok(r)
    }
    pub(crate) fn maintenance(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or("请先打开压缩包。")?;
        if matches!(a, Action::Rename | Action::Delete | Action::Add)
            && let Err(reason) = tab.check_editable()
        {
            self.announce(reason, cx);
            return Ok(());
        }
        match a {
            Action::Rename => self.rename_member(w, cx)?,
            Action::Delete => self.review_deletion(w, cx)?,
            Action::Add => self.add_sheet(vec![], w, cx)?,
            Action::Comment => {
                if tab.numbered() {
                    return Err("归档含重名条目，无法编辑压缩包注释。".into());
                }
                if !tab.data.listing.details.format.eq_ignore_ascii_case("zip") {
                    return Err("压缩包注释仅支持 ZIP 格式。".into());
                }
                let mut r = self.reviewed("comment-get")?;
                r.options.password = None;
                self.start(r.into(), Intent::Comment(tab.target()), w, cx);
            }
            Action::SaveNested => {
                let (id, _) = tab.nested.as_ref().ok_or("请选择一个内层压缩包。")?;
                let review = Arc::new(desktop::nested::review_writeback(*id, &tab.path)?);
                let ticket = Ticket::writeback(&tab.path, false, review.clone());
                let mut f = self.form(
                    FormType::Confirm(Box::new((ticket, Intent::Saved))),
                    "保存到外层压缩包",
                    "逐层写回",
                );
                f.nested_writeback_summary(&review);
                self.show(f, w, cx);
            }
            Action::SaveAs => self.save_as_sheet(w, cx)?,
            Action::Recycle => {
                tab.check_manual_recycle()?;
                let review = tab.review()?.reviewed_archive.ok_or("文件版本无法确认。")?;
                let path = tab.path.clone();
                let mut f = self.form(
                    FormType::Maintenance("recycle"),
                    "将原压缩包移到回收站？",
                    "移到回收站",
                );
                f.pair("原包", caption(&path));
                f.warn("回收成功后将关闭此标签，并移除对应的最近记录。原包发生变化时会停止。");
                f.destructive = true;
                f.sources = vec![path, review];
                self.show(f, w, cx);
            }
            Action::CopyPath | Action::CopyMemberPath | Action::CopyArchivePath => {
                self.copy_archive_paths(a, w, cx)?;
            }
            Action::CopyFiles => {
                let mut r = self.reviewed("extract")?;
                let browser = tab.browser().clone();
                browser.check_paths()?;
                if browser.selection_len() == 0 {
                    return Err("请选择要复制的文件或文件夹。".into());
                }
                r.require_selection = true;
                r.options.overwrite = "error".into();
                tab.scope_password(&mut r, "selection");
                let owner = tab.target();
                let generation = clipboard::reserve(self.hwnd, cx)?;
                self.background(
                    w,
                    cx,
                    move || {
                        // Expand the shared selection off the window thread.
                        r.options.selected = browser.selected_names();
                        let prepared = desktop::desktop::ClipboardSelection::new(
                            &r.options.selected,
                        )
                        .map(|files| {
                            r.dest = files.destination().to_owned();
                            (r, Arc::new(files))
                        });
                        Ok(prepared)
                    },
                    move |v, prepared, w, cx| {
                        if !generation.current(cx) || !owner.current(v) {
                            if generation.current(cx) {
                                v.announce("选区已改变，未复制文件。", cx);
                            }
                            cx.background_executor()
                                .spawn(async move { drop(prepared) })
                                .detach();
                            return;
                        }
                        match prepared {
                            Ok((r, files)) => {
                                v.start(r.into(), Intent::Clipboard { files, generation }, w, cx)
                            }
                            Err(error) => v.error(error, cx),
                        }
                    },
                );
            }
            Action::Properties => self.archive_properties(w, cx)?,
            Action::SelectedInfo => self.member_properties(w, cx)?,
            Action::Codepage => self.choose_codepage(w, cx)?,
            _ => return Err("未识别的归档操作。".into()),
        }
        Ok(())
    }
    pub(crate) fn edit_comment(
        &mut self,
        comment: String,
        keep_utf8: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab() else { return };
        let title = caption(&tab.name);
        let can_edit = tab.editable() && !comment.contains('\0');
        let mut req = request("comment-set", &tab.path);
        req.options = match tab.review() {
            Ok(opt) => opt,
            Err(e) => {
                self.error(e, cx);
                return;
            }
        };
        req.options.password = None;
        let mut f = self.form(
            FormType::Maintenance("comment"),
            "ZIP 注释",
            if can_edit { "保存" } else { "" },
        );
        f.width = 640.;
        f.pair("压缩包", title);
        if can_edit {
            f.ticket = Some(Box::new(req.into()));
            f.field("comment", "注释", &comment, "输入 ZIP 注释", None, cx);
            f.fields["comment"].update(cx, |field, _| field.multiline());
            f.values.insert("original-comment", comment);
            f.flags.insert("comment-utf8", keep_utf8);
            f.note("Enter 换行，Ctrl+Enter 保存。");
            f.focus = Some("comment");
        } else if comment.contains('\0') {
            f.warn("注释含有二进制数据。为保留原始内容，已停用编辑。");
            f.text(comment.replace('\0', "␀"));
        } else {
            f.text(comment);
        }
        self.show(f, w, cx);
    }
    pub(super) fn submit_maintenance(
        &mut self,
        mode: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or("窗口已关闭。")?;
        if mode.starts_with("session-") {
            return self.session_submit(mode, w, cx);
        }
        if mode == "image-list" {
            return self.preview_listed_image(w, cx);
        }
        let id = f.tab.ok_or("标签页已关闭。")?;
        if mode == "codepage" {
            return self.apply_codepage(w, cx);
        }
        if mode == "recycle" {
            let [path, revision] = f.sources.as_slice() else {
                return Err("请刷新压缩包后重新确认。".into());
            };
            let tab = self
                .tabs
                .iter()
                .find(|t| t.id == id)
                .ok_or("原标签已关闭。")?;
            tab.check_manual_recycle()?;
            if tab.path != *path || tab.review()?.reviewed_archive.as_ref() != Some(revision) {
                return Err("压缩包已变化，请刷新后重新确认。".into());
            }
            if isolated() {
                return Err("隔离测试保留所有原包。".into());
            }
            let (path, revision) = (path.clone(), revision.clone());
            self.commit_dialog(
                w,
                cx,
                move || desktop::recycle_paths(vec![path.clone()], revision).map(|_| path),
                |v, path, w, cx| {
                    v.done(w, cx);
                    v.forget_recycled(&path, w, cx);
                    v.notify("已移到回收站", cx);
                },
            );
            return Ok(());
        }
        if mode == "delete" {
            return self.submit_deletion(id, w, cx);
        }
        let mut ticket = f.ticket.as_deref().ok_or("文件已失效。")?.clone();
        let r = &mut ticket.request;
        let tab = self
            .tabs
            .iter()
            .find(|t| t.id == id)
            .ok_or("标签页已关闭。")?;
        tab.check_editable()?;
        if tab.path != r.path || tab.review()?.reviewed_archive != r.options.reviewed_archive {
            return Err("目录已更新，请重新确认。".into());
        }
        match mode {
            "rename" => {
                let name = f.value("name", cx);
                if let Err(message) = check_rename(&name) {
                    w.focus(&f.fields["name"].focus_handle(cx));
                    return Err(message.into());
                }
                r.inputs.push(name);
            }
            "add" => return self.submit_add(ticket, id, w, cx),
            "comment" => {
                r.name = f.value("comment", cx);
                if r.name == f.get("original-comment") {
                    self.done(w, cx);
                    self.announce("注释未变，已保留原包。", cx);
                    return Ok(());
                }
                // Count the actual bytes, including legacy code pages. Keep
                // the draft and the original archive on a size error.
                let size = qzip_core::archive_comment::edited_len(
                    &r.name,
                    r.options.codepage,
                    f.checked("comment-utf8"),
                );
                if size > usize::from(u16::MAX) {
                    w.focus(&f.fields["comment"].focus_handle(cx));
                    return Err(format!(
                        "注释占 {size} 字节，最多可保存 65535 字节。请缩短后重试。"
                    ));
                }
            }
            _ => return Err("无法执行此修改。".into()),
        }
        self.done(w, cx);
        self.start(ticket, Intent::Mutate, w, cx);
        Ok(())
    }
}

// Keep the original draft open and unchanged. The worker still checks the
// proposed path and the archive snapshot before attempting any mutation.
fn check_rename(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("名称不能为空。");
    }
    if qzip_core::engine::validate_new_member_name(name).is_ok() {
        return Ok(());
    }
    for part in name.split(['/', '\\']) {
        if part == ".." {
            return Err("包内名称不能包含上级目录“..”。");
        }
        if part.ends_with(' ') {
            return Err("文件名或文件夹名末尾有空格，请删除末尾的空格。");
        }
        if part != "." && part.ends_with('.') {
            return Err("文件名或文件夹名不能以英文句点结尾。");
        }
    }
    Err("请使用包内相对路径，避免空目录名、非法字符和 Windows 保留名称。")
}

#[cfg(test)]
mod rename_tests {
    use super::check_rename;

    #[test]
    fn preserve_spaces_inside_names_and_explain_invalid_components() {
        for valid in [
            "alpha 中文 β.txt",
            "子 目录/图 片.png",
            "./文档.txt",
            "目录/",
        ] {
            assert_eq!(check_rename(valid), Ok(()));
        }
        for (bad, reason) in [
            ("", "不能为空"),
            ("alpha 中文 β.txt ", "空格"),
            ("目录 /文件", "空格"),
            (r"目录.\文件", "句点"),
            ("../文件", "上级目录"),
            ("NUL.txt", "保留名称"),
            ("文件?.txt", "非法字符"),
            ("C:/文件", "相对路径"),
        ] {
            assert!(check_rename(bad).unwrap_err().contains(reason), "{bad}");
        }
    }
}
