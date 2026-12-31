//! Review the exact selection against the same archive snapshot used by the
//! engine. Derive recursive impact off the UI thread, even if the selection is
//! a single directory. Only the original selectors are submitted.
use super::*;

impl Work {
    pub(super) fn rename_member(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or("请先打开压缩包。")?;
        tab.check_editable()?;
        let item = tab.one()?;
        let mut r = self.reviewed("rename")?;
        r.inputs = vec![item.name.to_owned()];
        let mut f = self.form(FormType::Maintenance("rename"), "重命名", "保存名称");
        f.field(
            "name",
            "包内完整名称",
            &r.inputs[0],
            "保留目录前缀",
            None,
            cx,
        );
        f.focus = Some("name");
        f.ticket = Some(Box::new(r.into()));
        self.show(f, w, cx);
        Ok(())
    }

    pub(super) fn review_deletion(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or("请先打开压缩包。")?;
        tab.check_editable()?;
        let browser = tab.browser().clone();
        if browser.selection_len() == 0 {
            return Err("请先选择要删除的条目。".into());
        }
        let archive = caption(&tab.name);
        let nested = tab.nested.is_some();
        let mut request = self.reviewed("delete")?;
        let mut f = self.form(FormType::Maintenance("delete"), "删除包内条目", "");
        f.width = 570.;
        f.destructive = true;
        f.text("正在核对目录与所含文件…");
        self.show(f, w, cx);
        self.dialog_task(
            w,
            cx,
            move || {
                let impact = browser.selection_impact()?;
                request.inputs = browser.selected_names();
                if impact.is_empty() || request.inputs.is_empty() {
                    return Err("选择已失效，未删除任何条目。".into());
                }
                Ok((impact, request))
            },
            move |v, (impact, request), _, _| {
                let Some(f) = &mut v.form else { return };
                let files = impact.summary().files;
                let folders = impact.len() - files;
                let count = match (files, folders) {
                    (0, n) => format!("{n} 个文件夹"),
                    (n, 0) => format!("{n} 个文件"),
                    (n, m) => format!("{n} 个文件和 {m} 个文件夹"),
                };
                f.lines.clear();
                f.text(format!("将从“{archive}”中删除 {count}。"));
                f.impact = Some(Box::new(impact));
                f.add(Part::Table(RowText::Literal));
                f.warn(if nested {
                    "这会修改内层工作副本。保存到外层后才会更新原包。"
                } else {
                    "这会修改原压缩包，无法撤销。"
                });
                f.ticket = Some(Box::new(request.into()));
                f.cancel = "取消".into();
                f.submit = "确认删除".into();
            },
        );
        Ok(())
    }

    pub(super) fn submit_deletion(
        &mut self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let stale = "目录已更新，请重新确认。";
        let tab = self.tab().filter(|t| t.id == id).ok_or(stale)?;
        tab.check_editable()?;
        let revision = tab.review()?.reviewed_archive;
        let f = self.form.as_ref().ok_or(stale)?;
        let request = &f.ticket.as_ref().ok_or(stale)?.request;
        if f.impact.as_ref().is_none_or(|set| set.is_empty())
            || request.inputs.is_empty()
            || revision != request.options.reviewed_archive
            || tab.path != request.path
        {
            return Err(stale.into());
        }
        let ticket = *self
            .form
            .as_mut()
            .and_then(|f| f.ticket.take())
            .ok_or(stale)?;
        self.done(w, cx);
        self.start(ticket, Intent::Mutate, w, cx);
        Ok(())
    }
}
