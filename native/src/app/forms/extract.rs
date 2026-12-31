use super::*;
use qzip_core::engine::deep_extract::Settings;
mod conflicts;
pub(super) use conflicts::Comparison;
mod credentials;
mod folders;
mod location;
mod quick;
use crate::app::actions::Quick;
pub(super) use location::{Estimate, Location};
use qing_zip::batch::limits::{edit_gib, parse_gib};
use qing_zip::compression::number;

const POLICIES: &[(&str, &str)] = &[
    ("error", "停止并提示"),
    ("skip", "跳过已有文件"),
    ("rename", "为新文件改名"),
    ("overwrite", "核对后替换，仅限本次"),
];
pub(super) fn policies() -> Options {
    options(POLICIES)
}

impl Form {
    /// In a deep continuation, the worker permanently relinquishes the
    /// original consent on skip. Returning to another policy requires opt-in.
    pub(super) fn can_offer_recycle(&self) -> bool {
        !matches!(self.kind, FormType::Job(_))
            || matches!(self.get("overwrite"), "error" | "rename")
    }

    /// Use the same action for the footer, its accessible name and implicit
    /// Enter handling. A skipped deep job cannot renew the original consent.
    pub(super) fn recycle_action(&self) -> Option<&'static str> {
        if !self.checked("recycle") || !self.can_offer_recycle() {
            return None;
        }
        match self.kind {
            FormType::Extract if self.checked("deep") => Some("深度解压并回收原包"),
            FormType::Extract => Some("解压并回收原包"),
            FormType::Job(_) => Some("继续并回收原包"),
            _ => None,
        }
    }

    fn remembered_extraction(&self) -> Option<(u64, Option<&Settings>)> {
        let sheet = match self.kind {
            FormType::Extract => self,
            FormType::Confirm(_) => self.parent.as_deref()?,
            _ => return None,
        };
        if matches!(sheet.kind, FormType::Extract) && sheet.checked("remember") {
            let limits = sheet
                .ticket
                .as_deref()
                .and_then(|t| t.request.deep.as_ref());
            Some((sheet.tab?, limits))
        } else {
            None
        }
    }

    fn check_recycle_source(&self) -> Result<(), String> {
        let ticket = self.ticket.as_deref().ok_or("找不到归档。")?;
        let source = Path::new(&ticket.request.path);
        desktop::desktop::check_recycle_name(source)?;
        desktop::nested::check_recycle_available(source)
    }

    pub(super) fn limits(&mut self, s: &Settings, cx: &mut App) {
        for (id, label, value, placeholder) in [
            ("depth", "最大深度", s.depth.to_string(), "1 – 64，含原包"),
            ("archives", "压缩包数", s.archives.to_string(), "1 – 10000"),
            ("files", "累计文件数", s.files.to_string(), "含内层包"),
            ("bytes", "解码量 GiB", edit_gib(s.bytes), "累计解码量"),
            (
                "reserve",
                "预留空间 GiB",
                edit_gib(s.reserve_bytes),
                "保留可用空间",
            ),
        ] {
            self.field(id, label, value, placeholder, None, cx);
        }
        if matches!(self.kind, FormType::Job(_)) {
            // An active session already owns a private recovery directory.
            self.note("本次调整沿用已有恢复目录，已解码的文件和字节继续计入限额。");
        } else {
            self.field(
                "recovery",
                "恢复目录",
                s.recovery_directory.clone().unwrap_or_default(),
                "自动选择",
                Some(Picker::Recovery),
                cx,
            );
        }
    }
    pub(super) fn read_limits(&self, cx: &App) -> Result<Settings, String> {
        let value = |key, name, min, max| -> Result<u64, String> {
            number(&self.value(key, cx), name, min, max)?.ok_or_else(|| format!("请填写{name}。"))
        };
        let recovery = entered_path(&self.value("recovery", cx)).to_owned();
        if !recovery.is_empty() && !Path::new(&recovery).is_absolute() {
            return Err("恢复目录需要完整路径。".into());
        }
        Ok(Settings {
            depth: value("depth", "深度", 1, 64)? as usize,
            archives: value("archives", "压缩包数", 1, 10000)? as usize,
            files: value("files", "累计文件数", 1, u64::MAX)?,
            bytes: parse_gib(self.value("bytes", cx).trim())
                .filter(|&n| n > 0)
                .ok_or("请填写大于零的累计解码量（GiB）。")?,
            reserve_bytes: parse_gib(self.value("reserve", cx).trim())
                .ok_or("请填写有效的预留空间（GiB）。")?,
            recovery_directory: (!recovery.is_empty()).then_some(recovery),
            dedicated_output: true,
        })
    }
}
impl Work {
    pub(crate) fn extract(
        &mut self,
        mode: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or("请先打开压缩包。")?;
        let reviewed = tab.review()?;
        let b = tab.browser();
        let path = tab.path.clone();
        // Expansion of nested archives and the outer selection are
        // independent. Only recycling requires a whole-source operation.
        let all = mode == Action::ExtractRecycle;
        let selected = b.selection_len();
        if selected > 0 && !all {
            b.check_paths()?;
        }
        let range = if all {
            "all"
        } else if selected > 0 {
            "selection"
        } else if !b.folder().is_empty() {
            "folder"
        } else {
            "all"
        };
        let numbered = !tab.data.listing.details.conflicts.is_empty();
        let here = if let Action::Quick(flavor) = mode {
            Some(flavor)
        } else {
            None
        };
        let deep = !numbered
            && (mode == Action::Deep
                || here == Some(Quick::Deep)
                || (mode == Action::Extract && self.prefs.deep_extract));
        let smart = match here {
            Some(Quick::Smart) => true,
            Some(Quick::Direct) => false,
            _ => self.prefs.same_folder,
        };
        // A nested archive lives in private staging. Resolve the registered
        // outermost file for the destination, retaining the staging path only
        // as the reviewed engine input. Never reconstruct it from the title.
        let outer = tab
            .nested
            .as_ref()
            .map(|_| tab.archive_location())
            .transpose()?;
        let origin_archive = outer
            .as_ref()
            .map_or(path.as_str(), |location| location.outer.as_str());
        let dest = tab.last_destination.base(origin_archive, here.is_some());
        let mut req = request("extract", &path);
        req.options = reviewed;
        req.capture_revision = true;
        if here.is_some()
            && tab.can_quick_extract()
            && (tab.password.is_some() || !tab.password_required(range))
            && !dest.is_empty()
            && self.query(cx) == b.query()
        {
            req.smart = smart;
            req.dest = dest;
            if deep {
                self.deep_output(&mut req);
            }
            return self.quick_extraction(req, range, w, cx);
        }
        let recycle = mode == Action::ExtractRecycle;
        let can_recycle = tab.nested.is_none()
            && !tab.data.listing.multi_volume
            && tab.data.listing.details.conflicts.is_empty();
        let mut choices = options(&[("all", "整个压缩包")]);
        if !b.folder().is_empty() {
            choices.insert(
                0,
                (
                    "folder".into(),
                    format!("当前目录   ·   {}", caption(b.folder())),
                ),
            );
        }
        if selected > 0 {
            choices.insert(0, ("selection".into(), format!("已选 {selected} 项")));
        }
        let source = tab.target();
        let origin = parent(origin_archive);
        let title = caption(&tab.name);
        let filter_note =
            (selected == 0 && !b.query().is_empty()).then_some(if b.folder().is_empty() {
                "搜索仅筛选显示内容。未选择项目，将解压整个压缩包。"
            } else {
                "搜索仅筛选显示内容。未选择项目，请核对解压范围。"
            });
        let mut f = self.form(FormType::Extract, format!("解压   ·   {title}"), "解压");
        f.location = Some(Box::new(Location::new(source, origin)));
        f.width = 610.;
        f.focus = Some("dest");
        // Keep editable credentials in the masked field only.
        req.options.password = None;
        f.ticket = Some(Box::new(Ticket::from(req)));
        f.choice("range", "解压范围", choices, range);
        if let Some(note) = filter_note {
            f.note(note);
        }
        f.field(
            "dest",
            "保存到",
            dest,
            "选择目标文件夹",
            Some(Picker::Destination),
            cx,
        );
        f.shortcuts([
            (
                Action::Dialog("origin"),
                if outer.is_some() {
                    "外层目录"
                } else {
                    "原包目录"
                },
                "",
            ),
            (Action::Dialog("desktop"), "桌面", ""),
            (Action::Dialog("downloads"), "下载", ""),
            (Action::Dialog("documents"), "文档", ""),
            (Action::Dialog("pictures"), "图片", ""),
            (Action::Dialog("up"), "上一级", "parent"),
            (Action::Dialog("subfolders"), "子文件夹", "folder"),
        ]);
        f.check("smart", "智能创建同名目录", smart);
        f.add(Part::Destination);
        f.shortcuts([
            (Action::Dialog("copy-dest"), "复制预计路径", "copy"),
            (Action::Dialog("conflicts"), "查看同名文件", "list"),
        ]);
        if numbered {
            f.values.insert("overwrite", "rename".into());
            f.pair("同名文件", "为新文件改名");
            f.warn("存在同名条目，提取时将编号保留。原包不会回收。");
        } else {
            f.choice(
                "overwrite",
                "同名文件",
                policies(),
                if recycle && self.prefs.overwrite == "skip" {
                    "error"
                } else {
                    &self.prefs.overwrite
                },
            );
            f.check("deep", "深度解压内层压缩包", deep);
            f.show_when("deep", |f| {
                f.note("使用独立输出目录，遇到重名会编号。限制包含原包及重试时的解码工作。");
                f.button(Action::Tool("limits"), "调整深度解压限制", "settings");
            });
        }
        f.extraction_password(self.prefs.remember, cx);
        if recycle && !can_recycle {
            return Err("当前归档无法安全回收。".into());
        }
        f.check("completion", "完成选项", recycle);
        f.show_when("completion", |f| {
            if can_recycle {
                f.check("recycle", "整包解压并通过检查后，将原包移到回收站", recycle);
            }
            f.check("open", "完成后打开结果位置", self.prefs.open_after);
            f.check("close", "完成后关闭窗口", self.prefs.close_after);
            if !numbered && !recycle {
                f.check("remember", "记住解压方式和完成选项", true);
                f.note("成功后仅此标签沿用目标目录，替换授权只限本次。");
            }
        });
        self.show(f, w, cx);
        self.extraction_changed("range", w, cx);
        Ok(())
    }
    pub(super) fn members(&self, range: &str) -> Result<Vec<String>, String> {
        let tab = self.tab().ok_or("压缩包已经关闭。")?;
        let b = tab.browser();
        match range {
            "all" => Ok(vec![]),
            "selection" if b.selection_len() > 0 => {
                b.check_paths()?;
                Ok(b.selected_names())
            }
            "folder" if !b.folder().is_empty() => Ok(vec![b.folder().to_string()]),
            _ => Err("当前选择无效，请重新选择。".into()),
        }
    }
    pub(super) fn extraction_changed(&mut self, key: Key, w: &mut Window, cx: &mut Context<Self>) {
        if matches!(key, "range" | "deep" | "manual-root") {
            self.sync_extraction_password(key, w, cx);
        }
        if matches!(
            key,
            "range" | "recycle" | "deep" | "overwrite" | "completion"
        ) && let Some(f) = self.form.as_mut().filter(|f| f.checked("recycle"))
            && let Err(reason) = f.check_recycle_source()
        {
            f.error = reason;
        }
        if matches!(key, "range" | "smart" | "dest" | "deep") {
            self.estimate_location(w, cx);
        }
    }
    fn extract_ticket(&self, cx: &App) -> Result<(Ticket, Intent), String> {
        let f = self.form.as_ref().ok_or("解压面板已关闭。")?;
        let mut ticket = f.ticket.as_deref().ok_or("找不到归档。")?.clone();
        let req = &mut ticket.request;
        let tab = self
            .tab()
            .filter(|t| Some(t.id) == f.tab)
            .ok_or("原标签已关闭。")?;
        if f.location
            .as_deref()
            .is_none_or(|p| p.source != tab.target())
            || req.path != tab.path
            || req.options.reviewed_archive != tab.review()?.reviewed_archive
        {
            return Err("压缩包已变化，请刷新。".into());
        }
        req.dest = f.destination(cx)?;
        req.smart = f.checked("smart");
        req.options.selected = self.members(f.get("range"))?;
        req.require_selection = f.get("range") != "all";
        req.options.overwrite = f.get("overwrite").to_string();
        ticket.recycle = f.checked("recycle");
        if ticket.recycle {
            if req.require_selection
                || req.options.overwrite == "skip"
                || tab.nested.is_some()
                || tab.data.listing.multi_volume
                || !tab.data.listing.details.conflicts.is_empty()
            {
                return Err("回收仅适用于完整解压、无歧义且不跳过已有文件的单卷原包。".into());
            }
            f.check_recycle_source()?;
        }
        if f.checked("deep") {
            if req.options.overwrite == "overwrite" {
                return Err("深度解压使用独立目录，请选择停止、跳过或改名。".into());
            }
            self.deep_output(req);
        } else {
            // A draft can keep limits while the checkbox is off. Ordinary
            // extraction must not carry them to the worker or settings.
            req.deep = None;
        }
        f.apply_extraction_password(tab, &mut ticket, cx)?;
        Ok((
            ticket,
            Intent::Extract {
                open: f.checked("open"),
                close: f.checked("close"),
            },
        ))
    }
    pub(super) fn submit_extract(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (ticket, intent) = self.extract_ticket(cx)?;
        if ticket.request.operation == "extract"
            && (ticket.request.options.overwrite == "overwrite"
                || self
                    .form
                    .as_ref()
                    .is_some_and(|f| f.checked("reviewed-conflicts")))
        {
            return self.review_ticket_conflicts(ticket, intent, true, w, cx);
        }
        self.commit_extraction(ticket, intent, w, cx);
        Ok(())
    }

    pub(in crate::app::forms) fn commit_extraction(
        &mut self,
        mut ticket: Ticket,
        intent: Intent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = dispatch::check_extraction_context(&ticket) {
            self.error(error, cx);
            return;
        }
        let started = std::time::Instant::now();
        let mut record = jobs::Submission::prepare(&mut ticket, &intent, self.shell);
        if let Some((tab, limits)) = self.form.as_ref().and_then(Form::remembered_extraction) {
            record.remember_extraction(tab, &ticket, &intent, limits);
        }
        self.commit_dialog(
            w,
            cx,
            move || dispatch::submit_extraction(ticket),
            move |v, task, w, cx| {
                v.done(w, cx);
                v.track(record, intent, started, Ok(task), w, cx);
            },
        );
    }

    pub(super) fn output_shortcut(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or("解压窗口已关闭。")?;
        if key == "copy-dest" {
            let projected = f
                .projected(self.active_listing(), cx)?
                .ok_or("正在计算预计位置，请稍候。")?;
            clipboard::write_text(projected, self.hwnd, cx)?;
            let message = if f.checked("deep") {
                "已复制预计路径，重名时以任务结果中的编号为准"
            } else if f.get("overwrite") == "rename" {
                "已复制预计路径，重名时以任务结果中的新文件名为准"
            } else {
                "已复制预计路径"
            };
            self.announce_form(message, cx);
            return Ok(());
        }
        if matches!(key, "origin" | "up") {
            let plan = f
                .location
                .as_ref()
                .filter(|p| Some(p.source) == self.active_listing())
                .ok_or("压缩包或选区已变化，请重新打开解压面板。")?;
            let dest = if key == "origin" {
                plan.origin.clone()
            } else {
                parent(&f.destination(cx)?)
            };
            if !dest.is_empty() {
                self.form.as_mut().unwrap().set("dest", dest, cx);
                self.extraction_changed("dest", w, cx);
            }
            return Ok(());
        }
        self.dialog_task(
            w,
            cx,
            move || {
                let folders = desktop::desktop::known_folders()?;
                Ok(match key {
                    "desktop" => folders.desktop,
                    "pictures" => folders.pictures,
                    "documents" => folders.documents,
                    _ => folders.downloads,
                })
            },
            |v, value, w, cx| {
                v.form.as_mut().unwrap().set("dest", value, cx);
                v.extraction_changed("dest", w, cx);
            },
        );
        Ok(())
    }
}
