//! A draft remains editable until a worker accepts it. Only a reviewed
//! synchronisation request may carry a deletion list into the engine.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Matches {
    duplicates: BTreeSet<String>,
    existing: BTreeSet<String>,
}

fn collisions<'a>(inputs: &[String], targets: impl Iterator<Item = &'a str>) -> Matches {
    let mut result = Matches::default();
    let mut names = BTreeMap::new();
    for file in inputs {
        let name = leaf(file);
        let key = name.to_lowercase();
        if let Some(old) = names.insert(key, name) {
            result.duplicates.insert(old.to_owned());
        }
    }
    for target in targets {
        if let Some(name) = names.remove(&target.to_lowercase()) {
            result.existing.insert(name.to_owned());
            if names.is_empty() {
                break;
            }
        }
    }
    result
}

fn sample(items: BTreeSet<String>) -> String {
    let count = items.len();
    let mut names = items
        .into_iter()
        .take(4)
        .map(|s| caption(&s))
        .collect::<Vec<_>>()
        .join("、");
    if count > 4 {
        names.push_str(&format!(" 等 {count} 项"));
    }
    names
}

impl Form {
    fn update_add_label(&mut self) {
        let replacing = self.get("mode") == "add" && !self.get("existing").is_empty();
        self.destructive = replacing;
        self.submit = match self.get("mode") {
            "sync" => "核对同步清单",
            "fresh" | "update" => "更新",
            _ if replacing => "添加并替换",
            _ => "添加",
        }
        .into();
    }

    pub(in crate::app::forms) fn add_advice(&self) -> Vec<String> {
        let mut messages = Vec::new();
        if self.checked("matching") {
            messages.push("正在核对同名项目…".into());
        }
        if !self.get("duplicate").is_empty() {
            messages.push(format!("请移除来源中的重名项。{}", self.get("duplicate")));
        }
        if !self.get("existing").is_empty() {
            messages.push(format!("包内已有同名项目。{}", self.get("existing")));
        }
        if self.get("mode") == "sync" {
            messages.push("同步将移除所选范围内本地已缺失的条目，下一步核对删除清单。".into());
        }
        messages
    }

    pub(in crate::app::forms) fn add_visible(&self, part: &Part) -> bool {
        match part {
            Part::Input("password" | "confirm", _, _) | Part::Check("show-password", _) => {
                self.get("protect") == "enter" || self.checked("encrypt")
            }
            Part::Choice("encryption", _) => {
                matches!(self.get("protect"), "current" | "enter") || self.checked("encrypt")
            }
            _ => true,
        }
    }
}

impl Work {
    pub(crate) fn add_sheet(
        &mut self,
        inputs: Vec<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.edit_add(inputs, None, w, cx)
    }

    fn edit_add(
        &mut self,
        inputs: Vec<String>,
        restore: Option<(Ticket, bool, String)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or("请先打开压缩包。")?;
        tab.check_editable()?;
        let mut r = self.reviewed("add")?;
        r.dest = tab.browser().folder().to_owned();
        let title = format!("添加到 {}", caption(&tab.name));
        let encrypted = tab.browser().all_summary().encrypted > 0
            || tab.data.listing.header_encrypted == Some(true)
            || tab.password.is_some();
        let format = tab.data.listing.details.format.to_ascii_lowercase();
        let zip = matches!(format.as_str(), "zip" | "zipx");
        let zipx = format == "zipx" || tab.path.to_ascii_lowercase().ends_with(".zipx");
        let can_set = zip || format == "7z";
        let configured = r.options.password.is_some();
        let mut f = self.form(FormType::Maintenance("add"), title, "添加");
        f.width = 620.;
        f.pair(
            "包内位置",
            if r.dest.is_empty() {
                "根目录".into()
            } else {
                format!("/{}", caption(&r.dest))
            },
        );
        f.sources = inputs;
        f.add(Part::Sources);
        f.choice(
            "mode",
            "更新方式",
            options(&[
                ("add", "添加并替换同名文件"),
                ("update", "更新较新或同时间不同大小的文件，并添加新文件"),
                ("fresh", "仅更新已有文件"),
                ("sync", "同步所选范围"),
            ]),
            "add",
        );
        f.flags.insert("protected", encrypted);
        if encrypted {
            let mut choices = vec![("enter", "输入原包密码")];
            if configured {
                choices.insert(0, ("current", "沿用打开时的密码"));
            }
            f.choice(
                "protect",
                "写入密码",
                options(&choices),
                if configured { "current" } else { "enter" },
            );
            f.password(String::new(), false, cx);
        } else if can_set {
            f.check("encrypt", "为新写入的文件设置密码", false);
            f.password(String::new(), true, cx);
        }
        if zip {
            let mut choices = vec![
                ("", "自动沿用原包或使用 AES256"),
                ("AES256", "AES256"),
                ("AES192", "AES192"),
                ("AES128", "AES128"),
            ];
            if !zipx {
                choices.push(("ZipCrypto", "ZipCrypto"));
            }
            f.choice("encryption", "加密方式", options(&choices), "");
        }
        f.check(
            "access",
            "尽量保留来源文件的访问时间",
            self.prefs.add_preserve,
        );
        if let Some((old, had_password, error)) = restore {
            let previous = old.request;
            if previous.path != r.path || previous.dest != r.dest {
                return Err("请回到原压缩包的目标目录，再恢复添加清单。".into());
            }
            let mode = match previous.options.update_mode {
                UpdateMode::Add => "add",
                UpdateMode::Fresh => "fresh",
                UpdateMode::Update => "update",
                UpdateMode::Sync => "sync",
            };
            f.values.insert("mode", mode.into());
            f.flags
                .insert("access", previous.options.preserve_input_atime);
            if had_password {
                if encrypted {
                    f.values.insert("protect", "enter".into());
                } else if can_set {
                    f.flags.insert("encrypt", true);
                } else {
                    return Err("当前格式不再支持原草稿的加密选项。请重新选择。".into());
                }
                f.focus = Some("password");
                if let Some(algorithm) = previous.options.encryption {
                    if !f.options("encryption").iter().any(|(v, _)| *v == algorithm) {
                        return Err("加密选项已变更，请重新添加。".into());
                    }
                    f.values.insert("encryption", algorithm);
                }
            }
            f.sources = previous.inputs;
            f.error = error;
            if previous.options.reviewed_archive != r.options.reviewed_archive {
                f.warn("原包已经更新。请重新核对添加内容和目标位置。");
            }
        }
        f.ticket = Some(Box::new(r.into()));
        self.show(f, w, cx);
        self.add_changed("sources", cx);
        Ok(())
    }

    pub(in crate::app::forms) fn add_changed(&mut self, key: Key, cx: &mut Context<Self>) {
        let Some(f) = self.form.as_mut() else {
            return;
        };
        // Only a direct change to the checkbox updates the shared default.
        // Reviewing a sync or restoring a draft may carry an older value
        // than the one just selected in the two-pane file window.
        if key == "access" {
            qing_zip::preferences::set_add_preserve(f.checked(key), cx);
        }
        if key != "sources" {
            f.update_add_label();
            return;
        }
        f.projection += 1;
        f.values.remove("existing");
        f.values.remove("duplicate");
        f.update_add_label();
        let has_sources = !f.sources.is_empty();
        f.flags.insert("matching", has_sources);
        if !has_sources {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|t| Some(t.id) == f.tab) else {
            return;
        };
        let (id, epoch) = (f.id, f.projection);
        let browser = tab.browser().clone();
        let inputs = f.sources.clone();
        let task = cx
            .background_executor()
            .spawn(async move { collisions(&inputs, browser.child_names()) });
        cx.spawn(async move |this, cx| {
            let matches = task.await;
            let _ = this.update(cx, |v, cx| {
                let Some(f) = v
                    .form
                    .as_mut()
                    .and_then(|f| f.find_mut(id))
                    .filter(|f| f.projection == epoch)
                else {
                    return;
                };
                f.flags.insert("matching", false);
                f.values.insert("existing", sample(matches.existing));
                f.values.insert("duplicate", sample(matches.duplicates));
                f.update_add_label();
                cx.notify();
            });
        })
        .detach();
    }
}

impl Work {
    pub(super) fn submit_add(
        &mut self,
        mut ticket: Ticket,
        tab: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or("添加面板已关闭。")?;
        if f.sources.is_empty() {
            return Err("请选择要添加的文件或文件夹。".into());
        }
        if f.checked("matching") {
            return Err("正在核对来源名称，请稍后再提交。".into());
        }
        if !f.get("duplicate").is_empty() {
            return Err("多个来源会写入相同位置，请先移除重名项。".into());
        }
        let r = &mut ticket.request;
        let enter = f.get("protect") == "enter" || f.checked("encrypt");
        if enter {
            let Some(password) = f.credential(cx) else {
                self.field_focus("password", w, cx);
                return Err("请输入密码。".into());
            };
            if !f.checked("protected") && password != f.value("confirm", cx) {
                self.field_focus("confirm", w, cx);
                return Err("两次输入的密码不一致。".into());
            }
            r.options.password = Some(password);
        } else if f.get("protect") != "current" {
            r.options.password = None;
        }
        if f.checked("protected") && r.options.password.is_none() {
            return Err("新写入的文件需要原包密码。".into());
        }
        r.options.encryption = (r.options.password.is_some() && !f.get("encryption").is_empty())
            .then(|| f.get("encryption").to_owned());
        let intent = Intent::Add {
            tab,
            protected: r.options.password.is_some(),
        };
        r.options.update_mode = match f.get("mode") {
            "update" => UpdateMode::Update,
            "fresh" => UpdateMode::Fresh,
            "sync" => UpdateMode::Sync,
            "add" => UpdateMode::Add,
            _ => return Err("请确认更新方式。".into()),
        };
        r.inputs = f.sources.clone();
        r.options.preserve_input_atime = f.checked("access");
        if r.options.update_mode != UpdateMode::Sync {
            self.launch_add(ticket, intent, w, cx);
            return Ok(());
        }
        let check = r.clone();
        self.dialog_task(
            w,
            cx,
            move || {
                desktop::preview_sync_deletions(check.path, check.dest, check.inputs, check.options)
            },
            move |v, plan, w, cx| {
                ticket.request.options.reviewed_sync = Some(plan.revision);
                let mut f = v.form(
                    FormType::Confirm(Box::new((ticket, intent))),
                    "确认同步修改",
                    "确认同步",
                );
                f.destructive = !plan.removed.is_empty();
                f.text(format!(
                    "将删除包内 {} 项。提交时会再次核对来源与原包。",
                    plan.removed.len()
                ));
                if !plan.removed.is_empty() {
                    f.table(
                        plan.removed
                            .into_iter()
                            .map(|n| (caption(leaf(&n)), caption(&n)))
                            .collect(),
                    );
                    f.check("approve-sync", "已核对删除清单，按以上范围同步", false);
                }
                v.show(f, w, cx);
            },
        );
        Ok(())
    }

    pub(in crate::app::forms) fn launch_add(
        &mut self,
        ticket: Ticket,
        intent: Intent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.jobs.last().map(|j| j.id);
        self.start(ticket, intent, w, cx);
        if self.jobs.last().map(|j| j.id) != before {
            self.done(w, cx);
        }
    }

    pub(crate) fn restore_add(
        &mut self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let job = self.job(id).ok_or("任务不存在。")?;
        let Some((ticket, Intent::Add { tab, protected })) = &job.retry else {
            return Err("没有可恢复的添加清单。".into());
        };
        if !self
            .tab()
            .is_some_and(|t| t.id == *tab || t.path == ticket.request.path)
        {
            return Err("请先打开原压缩包和目标目录。".into());
        }
        let error = if job.status == "已取消" {
            "添加已取消，来源和设置已保留。".into()
        } else {
            messages::guidance(&job.error).unwrap_or_else(|| messages::diagnostic(&job.error))
        };
        let draft = (ticket.clone(), *protected, error);
        self.edit_add(Vec::new(), Some(draft), w, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{collisions, sample};
    #[test]
    fn case_and_directory_suffix_collisions_are_visible() {
        let inputs = [
            r"C:\src\file.TXT",
            r"D:\project\FILE.txt",
            r"C:\资料\",
            r"C:\new",
        ]
        .map(String::from);
        let report = collisions(&inputs, ["file.txt", "资料", "other"].into_iter());
        assert_eq!(sample(report.duplicates), "file.TXT");
        assert_eq!(report.existing.len(), 2);
        assert!(report.existing.contains("资料"));
    }
}
