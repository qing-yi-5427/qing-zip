use super::*;

fn check_encryption_change(
    key: Key,
    enabled: bool,
    has_input: impl Fn(Key) -> bool,
) -> Result<(), String> {
    if key == "encrypt" && !enabled {
        if has_input("password") {
            return Err("请先清空已填密码，再关闭加密。".into());
        }
        if has_input("confirm") {
            return Err("请先清空确认密码，再关闭加密。".into());
        }
    }
    Ok(())
}

impl Work {
    pub(crate) fn editing(&self, w: &Window, cx: &App) -> bool {
        self.form
            .as_ref()
            .is_some_and(|f| f.fields.values().any(|field| field.read(cx).focused(w)))
    }
    pub(crate) fn destructive_dialog(&self) -> bool {
        self.form
            .as_ref()
            .is_some_and(|f| f.destructive || f.recycle_action().is_some())
    }
    pub(crate) fn table_key(&mut self, key: &str, modified: bool, cx: &mut Context<Self>) {
        let Some(f) = self.form.as_mut() else {
            return;
        };
        if f.table_len() == 0 {
            if !modified && f.scroll.scroll_key(key) {
                cx.notify();
            }
            return;
        }
        let i = f.selected.unwrap_or(0);
        let last = f.table_len() - 1;
        let target = match key {
            "up" => i.saturating_sub(1),
            "down" => {
                if f.selected.is_none() {
                    0
                } else {
                    (i + 1).min(last)
                }
            }
            "pageup" => i.saturating_sub(6),
            "pagedown" => (i + 6).min(last),
            "home" => 0,
            "end" => last,
            _ => return,
        };
        navigation::reveal_row(&f.sources_scroll, target, f.table_row_height());
        self.inspect_row(target, cx);
    }
    pub(crate) fn inspect_row(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(f) = self.form.as_mut().filter(|f| f.table_len() > i) else {
            return;
        };
        if f.selected == Some(i) {
            return;
        }
        if matches!(f.kind, FormType::Job(_))
            && let Some(secret) = f.fields.get("password")
        {
            secret.update(cx, |field, cx| {
                field.set("", cx);
                field.reveal(false, cx);
            });
            for name in ["show-password", "remember-password", "recycle"] {
                f.flags.insert(name, false);
            }
        }
        f.selected = Some(i);
        f.selected_folder();
        f.sync_recovery_actions();
        f.edited();
        cx.notify();
    }
    pub(crate) fn change_option(
        &mut self,
        key: Key,
        value: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(f) = &mut self.form else {
            return Ok(());
        };
        if f.preview_state.hidden() {
            return Ok(());
        }
        if let Some(value) = value {
            if !f
                .options
                .get(key)
                .is_some_and(|v| v.iter().any(|e| e.0 == value))
            {
                return Err("选项已改变，请重新选择。".into());
            }
            f.set(key, value, cx);
        } else {
            let state = !f.checked(key);
            check_encryption_change(key, state, |k| {
                f.fields.get(k).map_or_else(
                    || !f.get(k).is_empty(),
                    |field| !field.read(cx).value().is_empty(),
                )
            })?;
            f.flags.insert(key, state);
            f.edited();
            if key == "show-password" {
                for k in ["password", "confirm"] {
                    if let Some(field) = f.fields.get(k) {
                        field.update(cx, |f, c| f.reveal(state, c));
                    }
                }
            }
        }
        if matches!(f.kind, FormType::Preview) && key == "encoding" {
            self.load_preview(w, cx)?;
        } else if matches!(f.kind, FormType::Maintenance("codepage")) && key == "codepage" {
            self.preview_names(w, cx)?;
        } else {
            self.field_changed(key, w, cx);
        }
        Ok(())
    }
    pub(in crate::app::forms) fn submit_source_path(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let form = self.form.as_ref().ok_or("输入窗口已关闭。")?;
        let path = form.path("path", cx)?;
        if !Path::new(&path).is_absolute() || leaf(&path).is_empty() {
            return Err("请输入文件或文件夹的完整路径。".into());
        }
        let parent = form.parent.as_ref().ok_or("来源清单已关闭。")?;
        let additions = sources::selection::prepare(&parent.sources, vec![path]);
        use sources::selection::Additions;
        if matches!(&additions, Additions::Ready(files) if files.is_empty()) {
            return Err("此来源已在清单中。".into());
        }
        self.dialog_task(
            w,
            cx,
            move || match additions {
                Additions::Ready(files) => {
                    let meta = std::fs::symlink_metadata(&files[0])
                        .map_err(|e| format!("无法读取来源。{e}"))?;
                    if !meta.is_file() && !meta.is_dir() {
                        return Err("请选择普通文件或文件夹。".into());
                    }
                    Ok(files)
                }
                Additions::Review(review) => {
                    let files = review.resolve(instance::canonical_compression_path)?;
                    if files.is_empty() {
                        return Err("此来源已在清单中。".into());
                    }
                    Ok(files)
                }
            },
            |v, files, w, cx| {
                v.dismiss(w, cx);
                v.append_sources(files, w, cx);
            },
        );
        Ok(())
    }
    pub(crate) fn drop_on_form(
        &mut self,
        files: Vec<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or("窗口已关闭。")?;
        if f.busy {
            self.notify("当前请求尚未完成，请稍后重试。", cx);
            return Ok(());
        }
        if f.intake_review() {
            self.intake(files, w, cx);
            return Ok(());
        }
        // Keyboard paste has no pointer target. Keep the established default
        // for sources and the single ordinary path on the focused sheet.
        if f.lines.iter().any(|l| matches!(l.part, Part::Sources)) {
            self.add_sources(files, w, cx);
            return Ok(());
        }
        let (key, kind) = if matches!(f.kind, FormType::Extract) {
            ("dest", intake_drop::Input::Folder)
        } else if f.fields.contains_key("path") {
            ("path", intake_drop::Input::File)
        } else if f.fields.contains_key("input") {
            ("input", intake_drop::Input::File)
        } else {
            return Err("请先关闭当前面板，再粘贴文件。".into());
        };
        self.drop_input(files, key, kind, w, cx)
    }
    pub(crate) fn dialog_action(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match key {
            "paste" => self.paste(w, cx),
            "source-path" => {
                if !self
                    .form
                    .as_ref()
                    .is_some_and(|f| f.lines.iter().any(|l| matches!(l.part, Part::Sources)))
                {
                    return Err("来源清单已关闭。".into());
                }
                let mut input = self.form(FormType::SourcePath, "从路径添加", "加入清单");
                input.width = 590.;
                input.focus = Some("path");
                input.field("path", "文件或文件夹", "", "输入或粘贴完整路径", None, cx);
                self.show(input, w, cx);
            }
            "clear-sources" | "undo-remove" | "remove-selected" | "unselect-sources"
            | "reset-names" | "keep-parent" => return self.edit_sources(key, None, w, cx),
            "copy-dest" | "desktop" | "documents" | "downloads" | "pictures" | "origin" | "up" => {
                return self.output_shortcut(key, w, cx);
            }
            "subfolders" | "folder-enter" | "folder-refresh" | "folder-up" => {
                return self.browse_folders(key, w, cx);
            }
            "conflicts" => return self.review_conflicts(false, w, cx),
            "save-profile" | "load-profile" => return self.profile_sheet(key, w, cx),
            "vault-add" | "vault-delete" | "vault-reveal" | "vault-fill" => {
                return self.vault_action(key, w, cx);
            }
            "open-drop" | "pack-drop" | "add-drop" | "copy-intake" | "intake-skip"
            | "intake-open" | "intake-pack" | "intake-deep" => {
                return self.intake_action(key, w, cx);
            }
            "column-set" | "column-toggle" | "column-up" | "column-down" | "columns-all"
            | "columns-reset" => return self.change_columns(key, cx),
            "recovery-refresh" => self.refresh_recovery(w, cx),
            "recovery-resume" => return self.resume_recovery(w, cx),
            "creation-location" => {
                let f = self.form.as_ref().ok_or("请选择文件。")?;
                let path = f.sources.get(f.index()?).ok_or("文件已失效。")?.clone();
                self.reveal(path, w, cx);
            }
            "stop-copying" => {
                if let Some(form) = self.form.as_mut().filter(|f| f.copying.is_some()) {
                    form.stop_copying();
                    w.focus(&self.root);
                    cx.notify();
                }
            }
            "creation-item" | "creation-retry" | "copy-created" | "copy-job" | "refresh-job"
            | "check-created" | "hash-filter" | "hash-copy" | "hash-copy-all" | "repair-job"
            | "rar-job" | "retry-job" | "deep-skip" | "deep-end" | "deep-resume"
            | "deep-records" | "retry-skips" | "retry-save" | "continue-repack"
            | "job-location" | "job-open" | "salvage" => {
                return self.job_action(key, w, cx);
            }
            "preview-reload"
            | "preview-text"
            | "copy-preview"
            | "session-save"
            | "session-close"
            | "session-chain-discard"
            | "session-chain-copy"
            | "session-edit"
            | "session-copy"
            | "session-discard"
            | "session-check"
            | "original"
            | "preview-next"
            | "preview-prev"
            | "preview-extract" => {
                return self.member_action(key, w, cx);
            }
            _ => return self.tool_action(key, w, cx),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::check_encryption_change;

    #[test]
    fn disabling_encryption_requires_both_fields_to_be_empty() {
        for first in [false, true] {
            for confirmation in [false, true] {
                let result = check_encryption_change("encrypt", false, |key| match key {
                    "password" => first,
                    "confirm" => confirmation,
                    _ => unreachable!(),
                });
                assert_eq!(result.is_err(), first || confirmation);
                if !first && confirmation {
                    assert!(result.unwrap_err().contains("确认密码"));
                }
            }
        }
        check_encryption_change("encrypt", true, |_| unreachable!()).unwrap();
        check_encryption_change("show-password", false, |_| unreachable!()).unwrap();
    }
}
