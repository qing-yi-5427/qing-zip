use super::*;
use qzip_core::engine::ArchiveTimestamp;
use qing_zip::{
    compression as spec,
    preferences::{PRESET_KEYS, Preset, TIME_KEYS},
};
mod profiles;
mod validation;
use validation::InputError;
mod series;
pub(crate) use series::Creation;

fn strings(v: &[&str]) -> Options {
    v.iter()
        .map(|&s| {
            (
                s.to_string(),
                if s.is_empty() {
                    "自动".to_owned()
                } else {
                    s.to_owned()
                },
            )
        })
        .collect()
}
fn mib(list: &[u64]) -> Options {
    let mut values = options(&[("", "自动")]);
    values.extend(list.iter().map(|x| (x.to_string(), format!("{x} MiB"))));
    values
}
fn toggle(value: &str) -> Option<bool> {
    match value {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

// A method whose word control is hidden must not erase a value the user
// can still use after switching back. Malformed text needs normal validation.
fn word_out_of_range(previous: (&str, &str), (format, method): (&str, &str), text: &str) -> bool {
    if previous == (format, method) {
        return false;
    }
    let Some((min, max)) = spec::word(format, method) else {
        return false;
    };
    text.trim()
        .parse::<u64>()
        .is_ok_and(|n| !(u64::from(min)..=u64::from(max)).contains(&n))
}

impl Work {
    pub(crate) fn show_create(
        &mut self,
        sources: Vec<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.creation_sheet(sources, false, w, cx);
    }
    pub(super) fn show_volume_create(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.creation_sheet(Vec::new(), true, w, cx);
    }
    fn creation_sheet(
        &mut self,
        sources: Vec<String>,
        volumes: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut f = self.form(FormType::Create, "新建压缩包", "开始压缩");
        f.width = 618.;
        f.sources = sources;
        f.aliases.resize(f.sources.len(), String::new());
        f.add(Part::Sources);
        f.field(
            "directory",
            "保存位置",
            "",
            "选择输出文件夹",
            Some(Picker::Directory),
            cx,
        );
        f.field(
            "filename",
            "文件名",
            "",
            "压缩包名称",
            Some(Picker::Archive),
            cx,
        );
        f.inline(548., |f| {
            f.choice(
                "format",
                "格式",
                spec::FORMATS
                    .iter()
                    .map(|(v, ext)| (v.to_string(), format!("{}   ·   {ext}", v.to_uppercase())))
                    .collect(),
                "zip",
            );
            f.choice("level", "压缩级别", vec![], "5");
        });
        f.values.insert("previous-format", "zip".into());
        if volumes {
            f.field("qa-volume", "分卷大小", "", "留空不分卷", None, cx);
            f.focus = Some("qa-volume");
        }
        f.inline(512., |f| {
            f.check("separate", "每个来源单独压缩", false);
            f.check("encrypt", "设置密码", false);
            f.check("advanced", "高级选项", false);
        });
        f.show_when("unsupported-encryption", |f| {
            f.warn("当前格式不支持加密。请更换格式，或取消设置密码。");
        });
        f.show_when("incompatible-encryption", |f| {
            f.warn("当前格式不支持加密。请更换格式，或清空密码后取消设置。");
        });
        f.show_when("encrypt", |f| {
            f.password(String::new(), true, cx);
            f.choice("encryption", "加密方式", vec![], "AES256");
            f.check("header", "加密文件名", true);
        });
        f.show_when("advanced", |f| {
            f.section("压缩参数");
            f.choice("method", "方法", vec![], "");
            if !volumes {
                f.field("qa-volume", "分卷大小", "", "留空不分卷", None, cx);
            }
            f.field("qa-threads", "线程数", "", "1 – 256，留空自动", None, cx);
            f.choice(
                "oa-dictionary",
                "字典大小",
                mib(&[1, 4, 16, 32, 64, 128, 256]),
                "",
            );
            f.field("oa-word-size", "字长或阶数", "", "自动", None, cx);
            f.choice(
                "oa-solid",
                "固实压缩",
                options(&[("", "自动"), ("true", "启用"), ("false", "禁用")]),
                "",
            );
            f.choice(
                "oa-solid-block",
                "固实块上限",
                mib(&[1, 16, 64, 256, 1024, 4096]),
                "",
            );
            for (key, caption) in [
                ("oa-store-mtime", "修改时间"),
                ("oa-store-ctime", "创建时间"),
                ("oa-store-atime", "访问时间"),
            ] {
                f.choice(
                    key,
                    caption,
                    options(&[("", "默认"), ("true", "保存"), ("false", "不保存")]),
                    "",
                );
            }
            f.choice(
                "oa-archive-time",
                "压缩包时间",
                options(&[("", "默认"), ("latest", "取来源中的最新时间")]),
                "",
            );
            f.check("oa-preserve-atime", "保留来源访问时间", false);
            f.check("oa-test-after", "压缩后检查完整性", true);
            f.button(Action::Dialog("save-profile"), "保存为预设…", "save");
        });
        f.profile_choices(self.profile_options());
        for (&key, value) in TIME_KEYS
            .iter()
            .filter_map(|k| self.prefs.compression_times.get(*k).map(|v| (k, v)))
        {
            f.apply_parameter(key, value, cx);
        }
        f.sync_creation("sources", cx);
        self.show(f, w, cx);
        self.refresh_creation(cx);
    }
    pub(crate) fn creation_changed(&mut self, key: Key, cx: &mut Context<Self>) {
        let Some(f) = self
            .form
            .as_mut()
            .filter(|f| matches!(f.kind, FormType::Create))
        else {
            return;
        };
        // Evaluate the final reconciled method. A format change can alter
        // the range without changing the method name. Restoring a draft,
        // choosing a preset or typing in the number must never clear it.
        let previous = matches!(key, "method" | "format" | "filename").then(|| {
            (
                f.get("previous-format").to_owned(),
                f.get("previous-method").to_owned(),
            )
        });
        f.mark_time_edit(key);
        f.sync_creation(key, cx);
        if let Some((format, method)) = previous
            && f.enabled_parameter("oa-word-size")
            && word_out_of_range(
                (&format, &method),
                (f.get("format"), f.get("method")),
                &f.value("oa-word-size", cx),
            )
        {
            let changed_format = f.get("format") != format;
            f.set("oa-word-size", "", cx);
            let message = if changed_format {
                "字长或阶数超出新格式的范围，已改为自动。"
            } else {
                "字长或阶数超出新方法的范围，已改为自动。"
            };
            self.announce_form(message, cx);
        }
        cx.notify();
    }
    pub(crate) fn alias(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let mut sub = self.form(FormType::Alias(i), "包内名称", "确定");
        let Some(f) = self.form.as_ref() else { return };
        let Some(path) = f.sources.get(i) else { return };
        sub.pair("来源", caption(path));
        let name = f
            .aliases
            .get(i)
            .filter(|n| !n.is_empty())
            .map_or_else(|| leaf(path), String::as_str);
        sub.field("alias", "包内名称", name, "只修改包内名称", None, cx);
        sub.note("可使用“目录/名称”保留一层上级目录，原文件名不变。");
        sub.focus = Some("alias");
        self.show(sub, w, cx);
    }
    pub(super) fn set_alias(
        &mut self,
        i: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().unwrap();
        let name = f.value("alias", cx).replace('\\', "/");
        if !spec::names::valid(&name) {
            return Err("请输入有效的包内名称，可包含一层上级目录。".into());
        }
        self.dismiss(w, cx);
        if let Some(f) = self.form.as_mut().filter(|f| f.aliases.len() > i) {
            f.aliases[i] = if name == leaf(&f.sources[i]) {
                String::new()
            } else {
                name
            };
            f.edited();
            f.project_names();
        }
        Ok(())
    }
    pub(super) fn submit_create(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self
            .jobs
            .iter()
            .any(|j| j.running() && j.operation == "create")
        {
            return Err("已有压缩任务运行，请稍后再提交。".into());
        }
        let f = self.form.as_mut().unwrap();
        let separate = f.checked("separate");
        let filename = if separate {
            String::new()
        } else {
            let typed = f.value("filename", cx);
            let (directory, name) = match spec::split_destination(&typed) {
                Ok(parts) => parts,
                Err(reason) => {
                    self.field_focus("filename", w, cx);
                    return Err(reason.into());
                }
            };
            if let Some(parent) = directory {
                f.set("directory", parent, cx);
                f.flags.insert("explicit-folder", true);
            }
            let normalized = spec::adjust_extension(name, f.get("format"));
            if normalized != typed {
                f.set("filename", normalized.clone(), cx);
            }
            normalized
        };
        let directory = entered_path(&f.value("directory", cx)).to_owned();
        if let Err(reason) = spec::check_directory(&directory, &f.sources) {
            self.field_focus("directory", w, cx);
            return Err(reason.into());
        }
        let options = f
            .creation_options(cx)
            .map_err(|issue| f.indicate(issue, w, cx))?;
        let draft = spec::Draft {
            sources: f.sources.clone(),
            aliases: f.aliases.clone(),
            format: f.get("format").into(),
            directory,
            filename,
            separate,
            verify: f.checked("oa-test-after"),
            options,
        };
        self.dialog_task(
            w,
            cx,
            move || draft.plan(),
            |v, plan, w, cx| {
                if plan.review {
                    let mut f = v.form(FormType::CreatePlan, "确认保存位置", "按计划创建");
                    f.width = 655.;
                    f.text(format!(
                        "将创建 {} 个压缩包。已有文件将保留，重名文件会另行编号。",
                        plan.tasks.len()
                    ));
                    f.table(
                        plan.tasks
                            .iter()
                            .map(|t| {
                                // Keep the engine input as the base name. Only
                                // the confirmation points to the first volume.
                                let path = &t.request.path;
                                if t.request.options.volume_bytes.is_some() {
                                    let first = format!("{path}.001");
                                    (caption(leaf(&first)), caption(&first))
                                } else {
                                    (caption(leaf(path)), caption(path))
                                }
                            })
                            .collect(),
                    );
                    if let Some(size) = plan
                        .tasks
                        .first()
                        .and_then(|t| t.request.options.volume_bytes)
                    {
                        f.pair("每卷上限", format!("{} MiB", size / (1 << 20)));
                        f.note("上方列出首卷。请将同一组分卷保存在一起，从 .001 打开。");
                    }
                    f.tasks = plan.tasks;
                    v.show(f, w, cx);
                } else {
                    v.create_tasks(plan.tasks, w, cx);
                }
            },
        );
        Ok(())
    }
    pub(super) fn create_tasks(
        &mut self,
        tasks: Vec<Ticket>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closing
            || self.form.is_none()
            || self
                .jobs
                .iter()
                .any(|j| j.running() && j.operation == "create")
        {
            self.error("已有压缩任务运行，请稍后再提交。", cx);
            return;
        }
        let start = std::time::Instant::now();
        let (series, control, events) = match dispatch::creation::Series::launch(tasks) {
            Ok(run) => run,
            Err(reason) => {
                if self
                    .form
                    .as_ref()
                    .is_some_and(|f| matches!(f.kind, FormType::CreatePlan))
                {
                    self.dismiss(w, cx);
                }
                self.error(reason, cx);
                return;
            }
        };
        let ticket = Ticket::from(request("create", &series.items[0].path));
        let f = self.form.as_mut().unwrap();
        let draft = if matches!(f.kind, FormType::CreatePlan) {
            f.parent.as_deref_mut().unwrap()
        } else {
            f
        };
        if spec::times(draft.get("format")) {
            let times = &mut self.prefs.compression_times;
            for key in TIME_KEYS {
                if draft.time_chosen(key) || !times.contains_key(key) {
                    times.insert(key.to_owned(), draft.parameter(key, cx));
                }
            }
            self.store.save_times(times, |key| draft.time_chosen(key));
        }
        let creation = Arc::new(Creation::take(series, draft, cx));
        self.done(w, cx);
        self.admit(
            ticket,
            Intent::Create(creation),
            Some((start, control, events)),
            w,
            cx,
        );
    }
}

impl Form {
    fn sync_output(&mut self, changed: Key, cx: &mut App) {
        let format = self.get("format").to_owned();
        match changed {
            "filename" => {
                let edited = self.value("filename", cx);
                self.flags.insert("explicit-name", !edited.is_empty());
                if !self.checked("separate")
                    && let Some(next) = spec::format_from_name(&edited)
                    && next != format
                {
                    self.values.insert("format", next.into());
                    self.values.insert("previous-format", next.into());
                }
            }
            "directory" => {
                self.flags.insert("explicit-folder", true);
            }
            "sources" => {
                let (directory, base) = spec::suggested_base(&self.sources).unwrap_or_default();
                self.values.insert("suggested-base", base);
                if !self.checked("explicit-folder") {
                    self.set("directory", directory, cx);
                }
                if !self.checked("explicit-name") {
                    self.suggest_name(cx);
                }
            }
            "format" if self.get("previous-format") != format => {
                if self.checked("explicit-name") {
                    let name = spec::adjust_extension(&self.value("filename", cx), &format);
                    self.set("filename", name, cx);
                } else {
                    self.suggest_name(cx);
                }
                self.values.insert("previous-format", format);
            }
            _ => {}
        }
    }
    fn suggest_name(&mut self, cx: &mut App) {
        let base = self.get("suggested-base");
        let name = if base.is_empty() {
            String::new()
        } else {
            format!("{base}{}", spec::extension(self.get("format")))
        };
        self.set("filename", name, cx);
    }
    fn sync_creation(&mut self, changed: Key, cx: &mut App) {
        // Keep the field focused while the user clears a previous secret.
        // Typing cannot alter any menu or the output projection.
        if matches!(
            changed,
            "password" | "confirm" | "show-password" | "qa-volume" | "qa-threads" | "oa-word-size"
        ) {
            return;
        }
        let previous = self.get("format").to_owned();
        self.sync_output(changed, cx);
        if changed == "directory" || changed == "filename" && previous == self.get("format") {
            return;
        }
        if matches!(changed, "sources" | "separate" | "retry") {
            self.project_names();
        }
        let format = self.get("format").to_owned();
        let f = format.as_str();
        let methods = spec::methods(f);
        self.options.insert("method", strings(methods));
        if !methods.contains(&self.get("method")) {
            self.values.insert("method", String::new());
        }
        let method = self.get("method");
        let level =
            spec::select_level(f, method, self.get("level").parse().ok(), false).unwrap_or(5);
        let (m, l) = spec::reconcile(f, method, level, changed == "level");
        let values = spec::levels(f, &m);
        self.options.insert(
            "level",
            values
                .iter()
                .map(|&n| {
                    let label = match n {
                        0 if matches!(f, "zip" | "7z" | "zipx" | "sfx" | "lzh") => "仅存储",
                        5 => "标准",
                        10 => "默认",
                        n if Some(&n) == values.last() => "最大压缩",
                        0 | 1 => "快速",
                        _ => "高压缩",
                    };
                    (n.to_string(), format!("{n}   ·   {label}"))
                })
                .collect(),
        );
        self.values.insert("level", l.to_string());
        // Dropdown actions replace 'method' before creation_changed runs.
        if self.get("previous-method") != m {
            self.values.insert("previous-method", m.clone());
        }
        self.values.insert("method", m);
        let alg = spec::algorithms(f);
        let incompatible = self.checked("encrypt") && alg.is_empty();
        let filled = incompatible
            && ["password", "confirm"].into_iter().any(|key| {
                self.fields
                    .get(key)
                    .is_some_and(|field| !field.read(cx).value().is_empty())
            });
        self.flags.insert("incompatible-encryption", filled);
        self.flags
            .insert("unsupported-encryption", incompatible && !filled);
        if (alg.is_empty() || !self.checked("encrypt")) && self.checked("show-password") {
            self.flags.insert("show-password", false);
            for key in ["password", "confirm"] {
                if let Some(field) = self.fields.get(key) {
                    field.update(cx, |input, cx| input.reveal(false, cx));
                }
            }
        }
        self.options.insert("encryption", strings(alg));
        if !alg.contains(&self.get("encryption")) {
            self.values.insert("encryption", "AES256".into());
        }
    }
    pub(super) fn enabled_parameter(&self, key: Key) -> bool {
        let f = self.get("format");
        let m = self.get("method");
        let store = self.get("level") == "0";
        match key {
            "level" => !spec::levels(f, m).is_empty(),
            "method" => spec::methods(f).len() > 1,
            "qa-volume" => spec::volumes(f),
            "qa-threads" => spec::threads(f),
            "oa-dictionary" => spec::seven(f) && !store && matches!(m, "" | "LZMA" | "LZMA2"),
            "oa-word-size" => !store && spec::word(f, m).is_some(),
            "oa-solid" | "header" => spec::seven(f),
            "oa-solid-block" => spec::seven(f) && !store && self.get("oa-solid") != "false",
            "filename" => !self.checked("separate"),
            "encrypt" => self.checked("encrypt") || !spec::algorithms(f).is_empty(),
            "encryption" => !spec::algorithms(f).is_empty(),
            "password" | "confirm" | "show-password" => {
                !spec::algorithms(f).is_empty() || self.checked("incompatible-encryption")
            }
            k if TIME_KEYS.contains(&k) => spec::times(f),
            _ => true,
        }
    }
    fn creation_options(&self, cx: &App) -> Result<EngineOptions, InputError> {
        let format = self.get("format");
        let method = self.get("method");
        let mut opts = EngineOptions::default();
        if self.enabled_parameter("level") {
            opts.level = Some(
                self.get("level")
                    .parse()
                    .map_err(|_| InputError::new("level", "压缩级别无效。"))?,
            );
        }
        if !method.is_empty() {
            opts.method = Some(method.into());
        }
        if self.checked("encrypt") {
            let alg = self.get("encryption");
            if !spec::algorithms(format).contains(&alg) {
                return Err(InputError::new(
                    "encryption",
                    "此格式不支持选定的加密方式。请更换格式或明确取消设置密码。",
                ));
            }
            let password = self
                .credential(cx)
                .ok_or_else(|| InputError::new("password", "请填写密码，或取消设置密码。"))?;
            if password != self.value("confirm", cx) {
                return Err(InputError::new("confirm", "两次输入的密码不一致。"));
            }
            if alg == "ZipCrypto" && password.bytes().any(|b| !(32..=127).contains(&b)) {
                return Err(InputError::new(
                    "password",
                    "此密码不能用于 ZipCrypto，请选择 AES256。",
                ));
            }
            opts.password = Some(password);
            opts.encryption = Some(alg.into());
            if spec::seven(format) {
                opts.header_encryption = Some(self.checked("header"));
            }
        }
        self.apply_creation_numbers(&mut opts, |key| self.value(key, cx))?;
        if spec::seven(format) {
            opts.solid = toggle(self.get("oa-solid"));
        }
        if spec::times(format) {
            opts.store_mtime = toggle(self.get("oa-store-mtime"));
            opts.store_ctime = toggle(self.get("oa-store-ctime"));
            opts.store_atime = toggle(self.get("oa-store-atime"));
            if self.get("oa-archive-time") == "latest" {
                opts.archive_timestamp = ArchiveTimestamp::Latest;
            }
            opts.preserve_input_atime = self.checked("oa-preserve-atime");
        }
        Ok(opts)
    }

    // Saving a preset shares the encoder bounds but never needs credentials,
    // a source selection or an output path.
    fn apply_creation_numbers(
        &self,
        opts: &mut EngineOptions,
        value: impl Fn(Key) -> String,
    ) -> Result<(), InputError> {
        let number = |key, name, min, max| {
            if self.enabled_parameter(key) {
                spec::number(&value(key), name, min, max)
                    .map_err(|message| InputError::new(key, message))
            } else {
                Ok(None)
            }
        };
        let mib = |key, name| number(key, name, 1, (1 << 33) - 1).map(|n| n.map(|v| v << 20));
        opts.volume_bytes = mib("qa-volume", "分卷大小")?;
        opts.dictionary_bytes = mib("oa-dictionary", "字典大小")?;
        opts.solid_block_bytes = mib("oa-solid-block", "固实块上限")?;
        opts.threads = number("qa-threads", "线程数", 1, 256)?.map(|n| n as u32);
        if let Some((min, max)) = spec::word(self.get("format"), self.get("method")) {
            opts.word_size =
                number("oa-word-size", "字长或阶数", min as u64, max as u64)?.map(|n| n as u32);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::word_out_of_range;

    #[test]
    fn changing_methods_resets_only_an_out_of_range_word_or_order() {
        for (format, from, to, input) in [
            ("zip", "Deflate", "Deflate64", "258"),
            ("zip", "", "PPMd", "17"),
            ("zip", "PPMd", "LZMA", "4"),
            ("7z", "LZMA2", "PPMd", "33"),
            ("sfx", "PPMd", "", "2"),
        ] {
            assert!(word_out_of_range((format, from), (format, to), input));
        }
    }

    #[test]
    fn format_changes_recheck_ranges_even_when_method_names_match() {
        for (from, to, method, value, reset) in [
            ("7z", "zip", "PPMd", "32", true),
            ("7z", "zip", "PPMd", "16", false),
            ("zip", "7z", "", "3", true),
            ("zip", "7z", "", "5", false),
            ("7z", "zip", "", "273", true),
            ("7z", "sfx", "", "273", false),
            ("zip", "iso", "", "3", false),
            ("7z", "zip", "", "3x", false),
        ] {
            assert_eq!(
                word_out_of_range((from, method), (to, method), value),
                reset
            );
        }
    }

    #[test]
    fn valid_hidden_unchanged_or_unparsed_word_values_are_not_reset() {
        for (format, from, to, input) in [
            ("zip", "Deflate", "Deflate64", "257"),
            ("zip", "Deflate64", "", "258"),
            ("zip", "LZMA", "PPMd", "16"),
            ("7z", "", "PPMd", " 32 "),
            ("sfx", "LZMA", "LZMA2", "5"),
            ("7z", "LZMA2", "Copy", "273"),
            ("zip", "Deflate", "Store", "258"),
            ("zip", "Deflate64", "Deflate64", "258"),
            ("zip", "Deflate", "PPMd", ""),
            ("zip", "Deflate", "PPMd", "12x"),
        ] {
            assert!(!word_out_of_range((format, from), (format, to), input));
        }
    }
}
