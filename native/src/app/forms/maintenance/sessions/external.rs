//! Opening an editor always starts with the visible, reviewed member. The
//! only draft kept after a password failure contains no reusable secret.
use super::*;

const CHANGED: &str = "请回到原标签，选中原来的文件。压缩包或编码已变化时，请重新发起外部编辑。";

fn same_archive(
    request: &Request,
    owner: Option<u64>,
    id: u64,
    path: &str,
    revision: Option<&str>,
    codepage: Option<u32>,
) -> bool {
    request.operation == "external-edit"
        && owner == Some(id)
        && request.path == path
        && revision.is_some_and(|s| !s.is_empty())
        && request.options.reviewed_archive.as_deref() == revision
        && request.options.codepage == codepage
}

fn reviewed_member(tab: &Tab, owner: Option<u64>, request: &Request) -> Result<bool, String> {
    if !tab.editable()
        || !same_archive(
            request,
            owner,
            tab.id,
            &tab.path,
            tab.data.listing.archive_revision.as_deref(),
            tab.codepage,
        )
    {
        return Err(CHANGED.into());
    }
    let entry = tab.one().map_err(|_| CHANGED)?;
    if entry.is_dir || entry.name != request.name {
        return Err(CHANGED.into());
    }
    Ok(entry.encrypted || tab.data.listing.header_encrypted == Some(true))
}

fn editor_ticket(
    mut ticket: Ticket,
    editor: String,
    protected: bool,
    input: Option<String>,
) -> Result<Ticket, String> {
    let req = &mut ticket.request;
    req.label = editor;
    req.password_id = None;
    ticket.remember = false;
    req.options.password = if protected {
        let password = input
            .filter(|p| !p.is_empty())
            .ok_or("请输入压缩包密码。")?;
        qzip_core::engine_password::validate(&password)
            .map_err(|_| "密码含有无法使用的控制字符，请重新输入。")?;
        Some(password)
    } else {
        None
    };
    Ok(ticket)
}

impl Work {
    pub(in crate::app::forms::maintenance) fn edit_external(
        &mut self,
        name: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or(CHANGED)?;
        tab.check_editable()?;
        // Keep the sheet credential-free even if a header was unlocked
        // earlier. In a mixed ZIP a plain sibling must stay plain.
        let mut req = request("external-edit", &tab.path);
        req.options.reviewed_archive = tab.data.listing.archive_revision.clone();
        req.options.codepage = tab.codepage;
        req.name = name;
        req.label = self.prefs.editor.clone();
        self.editor_review(req.into(), Some(tab.id), false, w, cx)
    }

    pub(in crate::app) fn prompt_external_retry(
        &mut self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let retry = self.job(id).and_then(|job| {
            let (draft, Intent::External) = job.retry.as_ref()? else {
                return None;
            };
            (job.operation == "external-edit"
                && job.status == "失败"
                && job.receipt.is_null()
                && job.progress.partial_output.is_none()
                && qzip_core::engine_password::password_error(&job.error))
            .then(|| (draft.clone(), job.origin_tab()))
        });
        let Some((ticket, owner)) = retry else {
            self.error("这项任务无法重试，请重新发起外部编辑。", cx);
            return;
        };
        if let Err(error) = self.editor_review(ticket, owner, true, w, cx) {
            self.error(error, cx);
        }
    }

    fn editor_review(
        &mut self,
        ticket: Ticket,
        owner: Option<u64>,
        retry: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or(CHANGED)?;
        let protected = reviewed_member(tab, owner, &ticket.request)? || retry;
        let origin = tab.archive_location()?.display;
        let mut f = self.form(
            FormType::Maintenance("session-launch"),
            if retry {
                "重新确认外部编辑"
            } else {
                "外部编辑"
            },
            if retry {
                "开始编辑"
            } else {
                "打开工作副本"
            },
        );
        f.pair("文件", caption(&ticket.request.name));
        f.pair("所在压缩包", caption(&origin));
        f.field(
            "editor",
            "编辑器",
            &ticket.request.label,
            "留空使用记事本",
            Some(Picker::Editor),
            cx,
        );
        if retry {
            f.warn("上次未能验证文件。请核对文件、编辑器和密码，再选择“开始编辑”。");
            f.destructive = true;
        }
        if protected {
            f.field("password", "压缩包密码", "", "输入本包的已知密码", None, cx);
            f.focus = Some("password");
            f.note("仅用于此会话，不保存密码。编辑器会使用解密后的副本，结束后仍会保留。");
        }
        f.note("先在编辑器中保存，再回到“编辑中的文件”核对并写回。关闭编辑器不会自动更新原包。");
        f.ticket = Some(Box::new(ticket));
        self.show(f, w, cx);
        Ok(())
    }

    pub(super) fn launch_editor(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or(CHANGED)?;
        let ticket = f.ticket.as_deref().ok_or(CHANGED)?;
        let protected = reviewed_member(self.tab().ok_or(CHANGED)?, f.tab, &ticket.request)?
            || f.fields.contains_key("password");
        let editor = f.value("editor", cx);
        if isolated() {
            let allowed = std::env::var("QING_ZIP_TEST_EDITOR").ok();
            if allowed.as_deref() != Some(editor.as_str())
                || !Path::new(&editor).starts_with(std::env::temp_dir())
            {
                return Err("隔离模式仅允许专用临时测试编辑器。".into());
            }
        }
        let ticket = editor_ticket(ticket.clone(), editor, protected, f.credential(cx))?;
        self.done(w, cx);
        self.start(ticket, Intent::External, w, cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{editor_ticket, request, same_archive};

    #[test]
    fn retry_requires_the_same_tab_archive_revision_and_decoding() {
        let mut req = request("external-edit", "left/report.zip");
        req.options.reviewed_archive = Some("v1".into());
        req.options.codepage = Some(936);
        let same =
            |tab, path, rev, encoding| same_archive(&req, Some(12), tab, path, rev, encoding);
        assert!(same(12, &req.path, Some("v1"), Some(936)));
        assert!(!same(13, &req.path, Some("v1"), Some(936)));
        assert!(!same(12, "right/report.zip", Some("v1"), Some(936)));
        assert!(!same(12, &req.path, Some("v2"), Some(936)));
        assert!(!same(12, &req.path, Some("v1"), Some(950)));
        assert!(!same(12, &req.path, None, Some(936)));
        req.options.reviewed_archive = None;
        assert!(!same_archive(
            &req,
            Some(12),
            12,
            &req.path,
            None,
            Some(936)
        ));
    }

    #[test]
    fn editor_credentials_are_explicit_scoped_and_never_remembered() {
        let mut req = request("external-edit", "report.zip");
        req.options.password = Some("previous".into());
        req.password_id = Some("previous".into());
        assert!(editor_ticket(req.clone().into(), String::new(), true, None).is_err());
        let mut ticket = super::Ticket::from(req);
        ticket.remember = true;
        let manual = Some(" fixture ".to_owned());
        let plain = editor_ticket(ticket.clone(), String::new(), false, manual.clone()).unwrap();
        assert!(plain.request.options.password.is_none());
        assert!(plain.request.password_id.is_none());
        assert!(!plain.remember);
        let locked = editor_ticket(ticket, "editor.exe".into(), true, manual.clone()).unwrap();
        assert_eq!(locked.request.label, "editor.exe");
        assert_eq!(locked.request.options.password, manual);
        assert!(locked.request.password_id.is_none());
        assert!(!locked.remember);
    }
}
