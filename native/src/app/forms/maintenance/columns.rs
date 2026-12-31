use super::*;
use qing_model::ColumnSpec;

fn display(spec: &ColumnSpec) -> (String, String) {
    (
        format!(
            "{}    {}",
            if spec.visible { "✓" } else { "—" },
            spec.id.label()
        ),
        format!("{} px", spec.width),
    )
}
fn current(f: &Form) -> Vec<ColumnSpec> {
    qing_model::columns(&f.data)
}
impl Work {
    pub(crate) fn columns(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let mut f = self.form(FormType::Columns, "详细信息列", "应用");
        let specs = qing_model::columns(&self.prefs.columns);
        f.data = serde_json::to_value(&specs).unwrap_or_default();
        f.table(specs.iter().map(display).collect());
        f.selected = Some(0);
        f.shortcuts([
            (Action::Dialog("column-toggle"), "显示或隐藏", "eye"),
            (Action::Dialog("column-up"), "上移", "up"),
            (Action::Dialog("column-down"), "下移", "down"),
        ]);
        f.field("width", "选中列宽度", "", "64 – 800 px，留空不变", None, cx);
        f.shortcuts([
            (Action::Dialog("column-set"), "设置所选列宽度", "check"),
            (Action::Dialog("columns-all"), "显示全部", "list"),
            (Action::Dialog("columns-reset"), "恢复默认", "refresh"),
        ]);
        f.check(
            "fit",
            "自动适应窗口，优先显示名称与大小",
            self.prefs.fit_columns,
        );
        self.show(f, w, cx);
    }
    pub(in crate::app::forms) fn change_columns(
        &mut self,
        key: Key,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_mut().ok_or("窗口已关闭。")?;
        let mut specs = current(f);
        let i = f.index()?;
        match key {
            "columns-all" => specs.iter_mut().for_each(|s| s.visible = true),
            "columns-reset" => {
                specs = qing_model::columns(&Value::Null);
                f.selected = Some(0);
                f.sources_scroll.scroll_to_item(0, ScrollStrategy::Top);
                f.set("width", "", cx);
            }
            "column-toggle" => {
                if specs[i].id == Column::Name {
                    return Err("名称列始终显示。".into());
                }
                specs[i].visible = !specs[i].visible;
            }
            "column-set" => {
                specs[i].width =
                    qing_zip::compression::number(&f.value("width", cx), "列宽", 64, 800)?
                        .ok_or("请输入列宽。")? as u16;
                f.set("width", "", cx);
            }
            _ => {
                let j = if key == "column-up" {
                    i.saturating_sub(1)
                } else {
                    (i + 1).min(specs.len() - 1)
                };
                specs.swap(i, j);
                f.selected = Some(j);
                f.sources_scroll.scroll_to_item(j, ScrollStrategy::Top);
            }
        }
        // Match the legacy behavior: any explicit customization opts out of
        // responsive hiding. Reset restores it, and the user can opt back in.
        f.flags.insert("fit", key == "columns-reset");
        f.edited();
        f.rows = specs.iter().map(display).collect();
        f.data = serde_json::to_value(&specs).unwrap_or_default();
        Ok(())
    }
    pub(in crate::app::forms) fn submit_columns(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self
            .form
            .as_ref()
            .is_some_and(|f| !f.value("width", cx).trim().is_empty())
        {
            self.change_columns("column-set", cx)?;
        }
        let f = self.form.as_ref().ok_or("窗口已关闭。")?;
        let specs = current(f);
        self.prefs.columns = f.data.clone();
        self.prefs.fit_columns = f.checked("fit");
        let mut reproject = Vec::new();
        for tab in &mut self.tabs {
            tab.horizontal.reset();
            let column = tab.viewport.request.order(tab.browser()).0;
            if !specs.iter().any(|c| c.id == column && c.visible) {
                tab.viewport.request.reset_order();
                reproject.push(tab.id);
            }
        }
        for id in reproject {
            self.project(id, cx);
        }
        self.save();
        self.dismiss(w, cx);
        Ok(())
    }
}
