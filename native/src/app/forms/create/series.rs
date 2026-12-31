//! Keep only the fields required to replan unpublished items. The engine
//! receives credentials through active requests, never through this draft.
use super::*;
use dispatch::creation::{Outcome, Series};

pub(crate) struct Creation {
    pub series: Arc<Series>,
    draft: SafeDraft,
    summary: std::sync::OnceLock<String>,
}

struct SafeDraft {
    fields: BTreeMap<Key, String>,
    values: BTreeMap<Key, String>,
    flags: BTreeMap<Key, bool>,
    sources: Vec<String>,
    aliases: Vec<String>,
}

impl SafeDraft {
    fn take(f: &mut Form, cx: &App) -> Self {
        let fields = [
            "directory",
            "filename",
            "qa-volume",
            "qa-threads",
            "oa-word-size",
        ]
        .into_iter()
        .map(|k| (k, f.value(k, cx)))
        .collect();
        let values = f
            .values
            .iter()
            .filter(|(k, _)| !matches!(**k, "password" | "confirm" | "profile"))
            .map(|(&k, v)| (k, v.clone()))
            .collect();
        let mut flags = f.flags.clone();
        flags.insert("show-password", false);
        Self {
            fields,
            values,
            flags,
            sources: std::mem::take(&mut f.sources),
            aliases: std::mem::take(&mut f.aliases),
        }
    }
}

impl Creation {
    pub(super) fn take(series: Arc<Series>, f: &mut Form, cx: &App) -> Self {
        Self {
            series,
            draft: SafeDraft::take(f, cx),
            summary: Default::default(),
        }
    }

    pub fn group(&self) -> bool {
        self.series.items.len() > 1
    }

    pub fn release_inputs(&mut self, cx: &App) {
        let inputs = std::mem::take(&mut self.draft.sources);
        let aliases = std::mem::take(&mut self.draft.aliases);
        cx.background_executor()
            .spawn(async move {
                drop((inputs, aliases));
            })
            .detach();
    }

    pub fn summary(&self) -> String {
        self.summary
            .get_or_init(|| {
                let (count, verified, pending) = self.series.counts();
                let mut text = format!("已创建 {count} / {} 个压缩包", self.series.items.len());
                if verified > 0 {
                    text.push_str(&format!("  ·  检查通过 {verified} 个"));
                }
                // A series stops at its first failed or interrupted item.
                // A stop between items has no separate cancelled member.
                match self.series.state(self.series.current(), false) {
                    Outcome::Cancelled => text.push_str("  ·  1 个取消"),
                    Outcome::Failed => text.push_str("  ·  1 个失败"),
                    Outcome::Unverified => text.push_str("  ·  1 个未完成检查"),
                    Outcome::CheckFailed => text.push_str("  ·  1 个检查未通过"),
                    Outcome::Inspect | Outcome::Unconfirmed => text.push_str("  ·  1 个需核对"),
                    Outcome::Created | Outcome::Verified | Outcome::Creating | Outcome::Pending => {
                    }
                }
                if pending > 0 {
                    text.push_str(&format!("  ·  {pending} 个未开始"));
                }
                text
            })
            .clone()
    }

    fn remaining(&self) -> impl Iterator<Item = usize> + '_ {
        let separate = self.draft.flags.get("separate") == Some(&true);
        (0..self.draft.sources.len()).filter(move |&i| {
            let k = if separate { i } else { 0 };
            k < self.series.items.len() && self.series.state(k, false).can_recreate()
        })
    }

    pub(in crate::app::forms) fn append(&self, f: &mut Form) {
        if self.remaining().next().is_some() {
            f.button(
                Action::Dialog("creation-retry"),
                "调整并重试未创建的项目",
                "refresh",
            );
        }
        // A form owns one table. A single split archive already lists its
        // volumes in reports, while a series lists archives with drill-down.
        if self.group() {
            f.section(self.summary());
            let mut selected = None;
            let rows = self
                .series
                .items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let receipt = item.receipt();
                    let state = self.series.state(i, false);
                    let outputs = receipt.map_or(&[][..], |r| r.outputs.as_slice());
                    let path = outputs.first().unwrap_or(&item.path);
                    if selected.is_none() && receipt.and_then(|r| r.openable()).is_some() {
                        selected = Some(i);
                    }
                    let count = if outputs.len() > 1 {
                        format!("  ·  {} 卷", outputs.len())
                    } else {
                        String::new()
                    };
                    (
                        format!(
                            "{}{}   {}{count}",
                            state.label(),
                            if receipt.is_some_and(|r| r.warning.is_some()) {
                                " · 有提示"
                            } else {
                                ""
                            },
                            caption(leaf(path))
                        ),
                        caption(path),
                    )
                })
                .collect();
            f.table_with(rows, RowText::Location);
            f.selected = selected.or(Some(0));
            f.button(Action::Dialog("creation-item"), "查看所选结果", "info");
        }
    }

    pub(in crate::app::forms) fn output(&self, f: &Form) -> Result<String, String> {
        let index = if self.group() { f.index()? } else { 0 };
        self.series
            .items
            .get(index)
            .and_then(|item| item.receipt())
            .and_then(|r| r.openable())
            .map(str::to_owned)
            .ok_or_else(|| "所选项目没有可确认的压缩包，请先检查目标目录。".into())
    }
}

impl Work {
    pub(in crate::app::forms) fn creation_item(
        &mut self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let i = self.form.as_ref().ok_or("请先选择结果。")?.index()?;
        let mut f = self.form(FormType::Message, "压缩结果", "");
        let c = self
            .job(id)
            .and_then(|j| j.creation.as_ref())
            .ok_or("找不到本轮压缩记录。")?;
        let item = c.series.items.get(i).ok_or("请重新选择。")?;
        f.pair("计划位置", caption(&item.path));
        f.pair("状态", c.series.state(i, false).label());
        if let Some(receipt) = item.receipt() {
            if let Some(text) = &receipt.error {
                f.warn(messages::guidance(text).unwrap_or_else(|| messages::diagnostic(text)));
            }
            if let Some(warning) = &receipt.warning {
                f.show_input_time_warning(warning);
            }
            if !receipt.outputs.is_empty() {
                let verified_path = receipt.openable().is_some();
                f.section(if verified_path {
                    format!("已生成 {} 个文件", receipt.outputs.len())
                } else {
                    format!("创建时记录的 {} 个路径", receipt.outputs.len())
                });
                f.table_with(
                    receipt
                        .outputs
                        .iter()
                        .map(|p| (caption(leaf(p)), caption(p)))
                        .collect(),
                    RowText::Location,
                );
                f.selected = Some(0);
                if verified_path {
                    f.sources = receipt.outputs.clone();
                    f.button(
                        Action::Dialog("creation-location"),
                        "查看所选文件位置",
                        "folder",
                    );
                }
            }
        }
        self.show(f, w, cx);
        Ok(())
    }

    pub(in crate::app::forms) fn retry_creation(
        &mut self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self
            .jobs
            .iter()
            .any(|j| j.operation == "create" && j.running())
        {
            return Err("请等待当前压缩任务完成。".into());
        }
        let c = self
            .job(id)
            .and_then(|j| j.creation.clone())
            .ok_or("找不到压缩草稿。")?;
        let mut inputs = Vec::new();
        let mut aliases = Vec::new();
        for i in c.remaining() {
            inputs.push(c.draft.sources[i].clone());
            aliases.push(c.draft.aliases.get(i).cloned().unwrap_or_default());
        }
        if inputs.is_empty() {
            return Err("没有可重新创建的项目。已写出的压缩包可单独重新检查。".into());
        }
        self.done(w, cx);
        self.show_create(inputs, w, cx);
        let f = self.form.as_mut().ok_or("无法恢复压缩草稿。")?;
        f.aliases = aliases;
        f.flags.extend(c.draft.flags.clone());
        f.values.extend(c.draft.values.clone());
        for (&k, v) in &c.draft.fields {
            f.set(k, v.clone(), cx);
        }
        f.sync_creation("retry", cx);
        if f.checked("encrypt") {
            f.error = "只恢复未创建的来源和设置，请重新输入密码。".into();
            self.field_focus("password", w, cx);
        }
        cx.notify();
        Ok(())
    }
}
