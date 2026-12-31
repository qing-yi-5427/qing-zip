use super::*;

impl Work {
    pub(crate) fn open_member(
        &mut self,
        a: Action,
        keyboard_cursor: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or("请先打开压缩包。")?;
        if tab.pending {
            return Err("请等待目录更新。".into());
        }
        // Enter and Space follow the keyboard cursor even when Ctrl moved it
        // outside a multi-selection. All menu and edit actions use tab.one().
        let member = match (&a, keyboard_cursor) {
            (Action::Enter | Action::Preview, Some(i)) => {
                let browser = tab.browser();
                browser.check_paths()?;
                browser.row(i).ok_or("当前项目不可用。")?
            }
            _ => tab.one()?,
        };
        if member.is_dir {
            let path = member.name.to_owned();
            self.navigate(Nav::Folder(path), cx);
            return Ok(());
        }
        let name = member.name.to_owned();
        if a == Action::EditExternal {
            self.edit_external(name, w, cx)?;
        } else if a == Action::Nested
            || a == Action::Enter && desktop::associations::has_archive_suffix(&name)
        {
            let mut r = self.reviewed("nested-open")?;
            r.name = name;
            self.start(r.into(), Intent::Nested, w, cx);
        } else {
            self.show_preview(
                preview::Member {
                    name,
                    encrypted: member.encrypted,
                    size: member.size,
                },
                a == Action::Enter,
                w,
                cx,
            )?;
        }
        Ok(())
    }
}
