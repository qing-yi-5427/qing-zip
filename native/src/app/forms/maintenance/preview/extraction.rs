//! Save exactly the displayed member. The browser selection may still point
//! at the first photo, and a nested archive's working path is transient.
use super::*;

fn selected_request(
    preview: &Request,
    member: &str,
    destination: String,
    policy: &str,
) -> Result<Request, String> {
    if member.is_empty() || preview.name != member {
        return Err("预览的文件已变化，请重新选择。".into());
    }
    if !matches!(policy, "error" | "rename" | "skip") {
        return Err("请重新选择同名文件的处理方式。".into());
    }
    let mut req = request("extract", &preview.path);
    req.dest = destination;
    req.options = preview.options.clone();
    req.options.selected = vec![preview.name.clone()];
    req.options.overwrite = policy.into();
    req.require_selection = true;
    req.capture_revision = true;
    Ok(req)
}

impl Work {
    pub(in crate::app::forms) fn preview_selected(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (preview, tab) = self.preview_owner()?;
        if !matches!(preview.kind, FormType::Preview) || preview.preview_state.hidden() {
            return Err("请等待预览核对完成。".into());
        }
        tab.browser().check_paths()?;
        let name = preview
            .ticket
            .as_ref()
            .ok_or("预览已失效。")?
            .request
            .name
            .clone();
        let path = parent(&tab.archive_location()?.outer);
        let mut save = self.form(FormType::Tool("preview-extract"), "解压当前文件", "解压");
        save.pair("文件", caption(&name));
        // Keep no second copy of the credentials in this child sheet.
        save.values.insert("preview-member", name);
        save.field(
            "dest",
            "保存到",
            path,
            "选择文件夹",
            Some(Picker::Destination),
            cx,
        );
        save.choice(
            "overwrite",
            "同名文件",
            options(&[("error", "停止"), ("rename", "自动改名"), ("skip", "跳过")]),
            &self.prefs.overwrite,
        );
        self.show(save, w, cx);
        Ok(())
    }

    pub(in crate::app::forms) fn submit_preview_extraction(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let save = self.form.as_ref().ok_or("解压窗口已关闭。")?;
        let preview = save
            .parent
            .as_deref()
            .filter(|f| matches!(f.kind, FormType::Preview) && f.tab == save.tab)
            .ok_or("预览已失效，请重新选择。")?;
        let tab = self.preview_tab(preview)?;
        tab.browser().check_paths()?;
        // Recheck the nested session but never replace the edited destination.
        if tab.nested.is_some() {
            tab.archive_location()?;
        }
        let source = &preview.ticket.as_ref().ok_or("预览已失效。")?.request;
        let mut req = selected_request(
            source,
            save.get("preview-member"),
            save.destination(cx)?,
            save.get("overwrite"),
        )?;
        let encrypted = preview.fields.contains_key("password");
        if encrypted {
            req.options.password = preview.credential(cx);
        }
        tab.scope_preview_password(&mut req, encrypted);
        let intent = Intent::Extract {
            open: self.prefs.open_after,
            close: false,
        };
        self.commit_extraction(req.into(), intent, w, cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{request, same_source, selected_request};

    #[test]
    fn preview_source_requires_the_same_archive_revision_and_filename_encoding() {
        let mut r = request("preview", "test.zip");
        assert!(!same_source(&r, "test.zip", &r.options));
        r.options.reviewed_archive = Some("first".into());
        r.options.codepage = Some(936);
        let current = r.options.clone();
        assert!(same_source(&r, "test.zip", &current));
        assert!(!same_source(&r, "other.zip", &current));
        r.options.codepage = Some(950);
        assert!(!same_source(&r, "test.zip", &current));
        r.options.codepage = current.codepage;
        r.options.reviewed_archive = Some("second".into());
        assert!(!same_source(&r, "test.zip", &current));
    }

    #[test]
    fn preview_saves_the_displayed_member_and_keeps_the_edited_destination() {
        let mut r = request("preview", "staging/inner.zip");
        r.name = "第二组/图.png".into();
        r.options.reviewed_archive = Some("revision".into());
        r.options.selected = vec!["第一组/图.png".into()];
        r.options.codepage = Some(950);
        let req = selected_request(&r, &r.name, "custom".into(), "rename").unwrap();
        assert_eq!(req.operation, "extract");
        assert_eq!(req.path, r.path);
        assert_eq!(req.dest, "custom");
        assert!(req.require_selection && req.capture_revision);
        assert_eq!(req.options.selected, [r.name.as_str()]);
        assert_eq!(req.options.codepage, r.options.codepage);
        assert_eq!(req.options.reviewed_archive, r.options.reviewed_archive);
        assert_eq!(req.options.overwrite, "rename");
        assert!(selected_request(&r, "第一组/图.png", "custom".into(), "error").is_err());
        assert!(selected_request(&r, &r.name, "custom".into(), "overwrite").is_err());
        r.name.clear();
        assert!(selected_request(&r, "", "custom".into(), "skip").is_err());
    }
}
