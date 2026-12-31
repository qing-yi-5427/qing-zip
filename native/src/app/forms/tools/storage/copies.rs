//! Build all display strings off the UI thread from a single recovery snapshot.
//! Keep each row beside its original selection token across nested save sheets.
use super::{Action, Form, Value, bytes, caption, edit_copies::RetainedView, leaf, navigation};
use std::collections::HashMap;

pub(super) struct List {
    rows: Vec<(String, String)>,
    choices: Value,
    selected: Option<usize>,
    nested: bool,
}

impl List {
    pub(super) fn new(items: Vec<RetainedView>) -> Self {
        let selected = items.iter().position(|item| item.readable);
        let nested = items.iter().any(|item| item.nested);
        // Qualify only repeated origins. #1 is the oldest, so adding a new
        // version does not renumber earlier copies of the same member.
        let mut numbers = HashMap::<String, usize>::new();
        for item in &items {
            *numbers.entry(caption(item.origin())).or_default() += 1;
        }
        numbers.retain(|_, count| *count > 1);
        let mut rows = Vec::with_capacity(items.len());
        let mut choices = Vec::with_capacity(items.len());
        for item in items {
            let origin = caption(item.origin());
            let mut title = String::new();
            if !item.readable {
                title.push_str("暂时无法读取   ·   ");
            }
            if let Some(n) = numbers.get_mut(&origin) {
                title.push_str(&format!("副本 {n}   ·   "));
                *n -= 1;
            }
            let time = item
                .modified_ms
                .and_then(qing_model::display_timestamp_millis)
                .unwrap_or_else(|| "修改时间未知".into());
            let size = item.bytes.map(bytes).unwrap_or_else(|| "大小未知".into());
            // Preserve the complete origin as the suffix of each UIA entry.
            title.push_str(&format!("{time}   ·   {size}   ·   {origin}"));
            let filename = leaf(&item.path);
            let external = (!item.nested).then_some(item.path.as_str());
            let location = external
                .map(caption)
                .unwrap_or_else(|| "内层归档副本".into());
            rows.push((title, format!("{}   ·   {location}", caption(filename))));
            choices.push(serde_json::json!({
                "selection": item.selection, "filename": filename, "readable": item.readable,
                "nested": item.nested, "path": external,
            }));
        }
        Self {
            rows,
            choices: Value::Array(choices),
            selected,
            nested,
        }
    }

    pub(super) fn show(self, form: &mut Form) {
        if self.rows.is_empty() {
            form.text("没有待找回的副本。");
            return;
        }
        if self.nested {
            form.warn(
                "内层归档副本暂存在系统临时目录，请在系统清理前另存。另存不会改动外层压缩包。",
            );
        } else {
            form.note("编辑副本独立保留，清理预览缓存不会删除这些文件。");
        }
        form.text("按修改时间从新到旧排列。另存为新文件前会再次核对来源。");
        form.table(self.rows);
        form.data = self.choices;
        form.button(Action::Dialog("open-recovery"), "打开所在位置", "folder");
        if self.selected.is_some() {
            form.submit = "另存所选副本".into();
        } else {
            form.warn("暂时无法读取副本。请关闭正在写入的编辑器，再重新打开列表。");
        }
        // Even an unavailable external file can still be located by its owner.
        let index = self.selected.unwrap_or(0);
        form.selected = Some(index);
        navigation::reveal_index(&form.sources_scroll, index);
    }
}

pub(super) fn chosen(
    choices: &Value,
    rows: &[(String, String)],
    index: usize,
) -> Result<(String, String, String), String> {
    let item = choices.get(index).ok_or("副本已失效。")?;
    if item["readable"] != true {
        return Err("未能核对编辑副本。请关闭正在写入的编辑器，重新打开恢复列表。".into());
    }
    let selection = item["selection"].as_str().ok_or("副本已失效。")?;
    let filename = item["filename"].as_str().ok_or("副本已失效。")?;
    let (version, _) = rows.get(index).ok_or("副本已失效。")?;
    Ok((selection.to_owned(), filename.to_owned(), version.clone()))
}

#[cfg(test)]
mod tests;
