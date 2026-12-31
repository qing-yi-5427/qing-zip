use super::*;
use qing_zip::preferences::ProfileEdit;

// The old settings editor could save just a format and a level. An
// unspecified method is the format default, never the current draft's codec.
// Explicit encoders still govern advanced presets, including Copy/Store.
fn profile_compression(p: &Preset) -> (String, u8) {
    let format = p.format.as_str();
    let method = p
        .parameters
        .get("method")
        .and_then(Value::as_str)
        .filter(|m| spec::methods(format).contains(m))
        .unwrap_or_default();
    let level = spec::select_level(format, method, p.level, p.level_version != 2).unwrap_or(5);
    spec::reconcile(format, method, level, method.is_empty())
}

fn option_text(key: Key, value: &Value) -> String {
    match (key, value.as_str()) {
        // 0.18 used the literal "default". Native choices use "" for the
        // default. Normalize on use, leaving the imported preset untouched.
        ("oa-archive-time", Some("default")) => String::new(),
        (_, Some(text)) => text.to_owned(),
        (_, None) => value.to_string(),
    }
}

// A preset describes one format. Disabled controls have typed, neutral
// values in the persisted schema, even if the draft keeps other choices.
fn inactive_value(key: Key) -> Value {
    match key {
        "oa-preserve-atime" => Value::Bool(false),
        _ => Value::String(String::new()),
    }
}

impl Form {
    fn preset_parameters(
        &self,
        read: impl Fn(Key) -> Value,
    ) -> Result<BTreeMap<String, Value>, String> {
        let parameters: BTreeMap<_, _> = PRESET_KEYS
            .into_iter()
            .chain(TIME_KEYS)
            .map(|key| {
                let value = if self.enabled_parameter(key) {
                    read(key)
                } else {
                    inactive_value(key)
                };
                (key.to_string(), value)
            })
            .collect();
        self.apply_creation_numbers(&mut EngineOptions::default(), |key| {
            parameters[key].as_str().unwrap_or_default().to_owned()
        })
        .map_err(|issue| issue.message)?;
        Ok(parameters)
    }

    pub(super) fn parameter(&self, key: Key, cx: &App) -> Value {
        if let Some(flag) = self.flags.get(key) {
            return Value::Bool(*flag);
        }
        Value::String(self.value(key, cx))
    }
    // Loading preferences and recovering a previous job populate the
    // draft, but only manual choices and an applied preset carry edit intent.
    pub(super) fn mark_time_edit(&mut self, key: Key) {
        if let Some(i) = TIME_KEYS.iter().position(|k| *k == key) {
            self.time_edits[i] = true;
        }
    }
    pub(super) fn time_chosen(&self, key: &str) -> bool {
        TIME_KEYS
            .iter()
            .position(|k| *k == key)
            .is_some_and(|i| self.time_edits[i])
    }

    pub(super) fn apply_parameter(&mut self, key: Key, value: &Value, cx: &mut App) -> bool {
        if let Some(flag) = self.flags.get_mut(key) {
            if let Some(v) = value.as_bool() {
                *flag = v;
                return true;
            }
        } else {
            let v = option_text(key, value);
            if self
                .options
                .get(key)
                .is_none_or(|opts| opts.iter().any(|(k, _)| k == &v))
            {
                self.set(key, v, cx);
                return true;
            }
        }
        false
    }
}
impl Work {
    pub(super) fn profile_options(&self) -> Options {
        self.prefs
            .profiles
            .iter()
            .enumerate()
            .map(|(i, p)| {
                (
                    i.to_string(),
                    format!("{}   ·   {}", p.name, p.format.to_uppercase()),
                )
            })
            .collect()
    }
    pub(crate) fn profile_sheet(
        &mut self,
        action: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut f = match action {
            "save-profile" => {
                // Keep the editable fields visible when a number needs correction.
                let draft = self.form.as_mut().ok_or("没有压缩草稿。")?;
                draft
                    .apply_creation_numbers(&mut EngineOptions::default(), |key| {
                        draft.value(key, cx)
                    })
                    .map_err(|issue| draft.indicate(issue, w, cx))?;
                let mut f = self.form(FormType::Tool("save-profile"), "保存压缩预设", "保存");
                f.field("name", "预设名称", "", "输入名称", None, cx);
                f.focus = Some("name");
                f.note("仅记录格式、级别、方法和高级选项。");
                f
            }
            "load-profile" => {
                let i = self
                    .form
                    .as_ref()
                    .ok_or("没有压缩草稿。")?
                    .get("profile")
                    .parse::<usize>()
                    .map_err(|_| "请选择预设。")?;
                let p = self.prefs.profiles.get(i).ok_or("找不到预设。")?;
                let text = format!(
                    "将按“{}”更新为 {} 格式和对应压缩参数。",
                    p.name,
                    p.format.to_uppercase()
                );
                let mut f = self.form(FormType::Tool("load-profile"), "套用压缩预设", "应用");
                f.text(text);
                f.data = Value::from(i);
                f
            }
            _ => {
                let file = self.store.shared()?;
                let mut f = self.form(FormType::Tool("profiles"), "管理压缩预设", "");
                f.tab = None;
                self.show(f, w, cx);
                self.dialog_task(
                    w,
                    cx,
                    move || file.compression(),
                    |v, (profiles, _), _, cx| {
                        v.prefs.profiles = profiles;
                        let items = v.profile_options();
                        if let Some(f) = v.form.as_mut() {
                            if items.is_empty() {
                                f.text("暂无预设。在新建压缩包的高级选项中可以保存常用设置。");
                            } else {
                                f.choice("profile", "预设", items, "0");
                                f.cancel = "取消".into();
                                f.submit = "删除所选预设".into();
                                f.destructive = true;
                            }
                        }
                        cx.notify();
                    },
                );
                return Ok(());
            }
        };
        f.tab = None;
        self.show(f, w, cx);
        Ok(())
    }
    pub(crate) fn change_profile(
        &mut self,
        action: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().unwrap();
        match action {
            "save-profile" | "replace-profile" => {
                let name = f.value("name", cx).trim().to_owned();
                if name.is_empty() || name.chars().count() > 80 {
                    return Err("请填写不超过 80 字的预设名称。".into());
                }
                let index = self.prefs.profiles.iter().position(|p| p.name == name);
                if index.is_some() && action == "save-profile" {
                    let f = self.form.as_mut().unwrap();
                    f.kind = FormType::Tool("replace-profile");
                    f.submit = "确认替换".into();
                    f.values.insert("original", name);
                    return Err("已存在同名预设，再次确认后会替换它。".into());
                }
                if index.is_some() && action == "replace-profile" && name != f.get("original") {
                    let f = self.form.as_mut().unwrap();
                    f.values.insert("original", name);
                    return Err("预设名称已更改，请重新确认替换。".into());
                }
                let d = f.parent.as_ref().ok_or("没有压缩草稿。")?;
                let p = Preset {
                    name,
                    format: d.get("format").into(),
                    level: if d.enabled_parameter("level") {
                        d.get("level").parse().ok()
                    } else {
                        None
                    },
                    level_version: 2,
                    parameters: d.preset_parameters(|key| d.parameter(key, cx))?,
                };
                let expected = index.map(|i| self.prefs.profiles[i].clone());
                self.publish_profile(ProfileEdit::Set { expected, next: p }, w, cx)?;
            }
            "load-profile" => {
                let i = f.data.as_u64().ok_or("未选择预设。")? as usize;
                let p = self.prefs.profiles.get(i).cloned().ok_or("预设已删除。")?;
                if spec::extension(&p.format).is_empty() {
                    return Err("此预设的格式已经不可用。".into());
                }
                self.dismiss(w, cx);
                let d = self.form.as_mut().ok_or("没有压缩草稿。")?;
                d.set("format", p.format.clone(), cx);
                let (method, level) = profile_compression(&p);
                d.set("method", method, cx);
                d.set("level", level.to_string(), cx);
                for key in PRESET_KEYS.into_iter().chain(TIME_KEYS) {
                    if key != "method"
                        && let Some(v) = p.parameters.get(key)
                        && d.apply_parameter(key, v, cx)
                    {
                        d.mark_time_edit(key);
                    }
                }
                d.sync_creation("format", cx);
                if !spec::times(&p.format) {
                    d.time_edits.fill(false);
                }
                // Older presets could carry hidden values. Normalize only
                // this loaded draft, leaving the saved record untouched.
                for key in PRESET_KEYS.into_iter().chain(TIME_KEYS) {
                    if !d.enabled_parameter(key) {
                        d.apply_parameter(key, &inactive_value(key), cx);
                    }
                }
            }
            _ => {
                let i = f
                    .get("profile")
                    .parse::<usize>()
                    .map_err(|_| "请选择预设。")?;
                let old = self.prefs.profiles.get(i).cloned().ok_or("请选择预设。")?;
                self.publish_profile(ProfileEdit::Remove(old), w, cx)?;
            }
        }
        Ok(())
    }

    fn publish_profile(
        &mut self,
        edit: ProfileEdit,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let file = self.store.shared()?;
        let removing = matches!(edit, ProfileEdit::Remove(_));
        self.commit_dialog(
            w,
            cx,
            move || file.edit(edit),
            move |v, update, w, cx| {
                v.prefs.profiles = update.profiles;
                let items = v.profile_options();
                if !update.applied {
                    if let Some(f) = v.form.as_mut() {
                        if removing {
                            f.options.insert("profile", items);
                            f.values.insert("profile", String::new());
                        } else {
                            f.kind = FormType::Tool("save-profile");
                            f.submit = "保存".into();
                            if let Some(d) = f.parent.as_deref_mut() {
                                d.profile_choices(items);
                            }
                        }
                    }
                    v.error("其他窗口更改了这个预设。请核对最新设置后重试。", cx);
                    return;
                }
                v.dismiss(w, cx);
                if !removing && let Some(d) = v.form.as_mut() {
                    d.profile_choices(items);
                }
                v.notify(
                    if removing {
                        "预设已删除"
                    } else {
                        "预设已保存"
                    },
                    cx,
                );
            },
        );
        Ok(())
    }

    // Refresh a long-running workspace after Explorer saved new presets. Do
    // not change a sheet that has already been edited, covered or retried.
    pub(super) fn refresh_creation(&mut self, cx: &mut Context<Self>) {
        if self.shell {
            return;
        }
        let (Ok(file), Some(f)) = (self.store.shared(), &self.form) else {
            return;
        };
        let (id, generation) = (f.id, f.generation);
        let task = cx
            .background_executor()
            .spawn(async move { file.compression() });
        cx.spawn(async move |this, cx| {
            let Ok((profiles, times)) = task.await else {
                return;
            };
            let _ = this.update(cx, |v, cx| {
                if !v
                    .form
                    .as_ref()
                    .is_some_and(|f| f.id == id && f.generation == generation && !f.busy)
                    || v.popup.is_some()
                {
                    return;
                }
                let profiles_changed = profiles != v.prefs.profiles;
                let times_changed = times != v.prefs.compression_times;
                if !profiles_changed && !times_changed {
                    return;
                }
                v.prefs.profiles = profiles;
                v.prefs.compression_times = times;
                let options = v.profile_options();
                if let Some(d) = &mut v.form {
                    if profiles_changed {
                        d.profile_choices(options);
                    }
                    if times_changed {
                        for key in TIME_KEYS {
                            if let Some(value) = v.prefs.compression_times.get(key) {
                                d.apply_parameter(key, value, cx);
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Form {
    pub(super) fn profile_choices(&mut self, items: Options) {
        if self.options.contains_key("profile") {
            self.options.insert("profile", items);
            self.values.insert("profile", String::new());
        } else if !items.is_empty() {
            self.choice("profile", "套用预设", items, "");
            self.button(Action::Dialog("load-profile"), "应用当前预设", "check");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Form, FormType, PRESET_KEYS, Palette, Scheme, TIME_KEYS, Value, WindowAppearance};

    #[test]
    fn basic_presets_choose_their_own_level_and_method() {
        for (format, stored) in [
            ("zip", "Store"),
            ("zipx", "Store"),
            ("7z", "Copy"),
            ("sfx", "Copy"),
        ] {
            let mut p = super::Preset {
                format: format.into(),
                level_version: 2,
                level: Some(0),
                ..Default::default()
            };
            assert_eq!(super::profile_compression(&p), (stored.to_owned(), 0));
            p.level = Some(9);
            assert_eq!(super::profile_compression(&p), (String::new(), 9));
            p.parameters.insert("method".into(), stored.into());
            assert_eq!(super::profile_compression(&p), (stored.to_owned(), 0));
            p.parameters.insert("method".into(), "unknown".into());
            assert_eq!(super::profile_compression(&p), (String::new(), 9));
        }
    }

    #[test]
    fn advanced_method_and_old_level_versions_keep_their_own_ranges() {
        let mut p = super::Preset {
            format: "7z".into(),
            level_version: 2,
            level: Some(9),
            ..Default::default()
        };
        p.parameters.insert("method".into(), "Brotli".into());
        assert_eq!(super::profile_compression(&p), ("Brotli".into(), 9));
        p.parameters.clear();
        p.format = "brotli".into();
        p.level_version = 1;
        assert_eq!(super::profile_compression(&p), (String::new(), 11));
    }

    #[test]
    fn translate_only_the_legacy_default_archive_timestamp() {
        let old = Value::from("default");
        assert_eq!(super::option_text("oa-archive-time", &old), "");
        assert_eq!(super::option_text("oa-store-mtime", &old), "default");
        assert_eq!(
            super::option_text("oa-archive-time", &"latest".into()),
            "latest"
        );
        assert_eq!(old, "default");
    }

    fn draft(format: &str, method: &str) -> Form {
        let theme = Palette::resolve(Scheme::Light, WindowAppearance::Light);
        let mut form = Form::new(1, None, theme, FormType::Create, "", "");
        form.values.insert("format", format.into());
        form.values.insert("method", method.into());
        form.values.insert("level", "5".into());
        form
    }

    #[test]
    fn inherited_values_are_not_edits_and_flags_are_independent() {
        let mut f = draft("zip", "");
        f.values.insert("oa-archive-time", "latest".into());
        f.flags.insert("oa-preserve-atime", true);
        f.mark_time_edit("format");
        assert!(TIME_KEYS.iter().all(|key| !f.time_chosen(key)));
        f.mark_time_edit("oa-preserve-atime");
        f.mark_time_edit("oa-store-ctime");
        assert!(f.time_chosen("oa-preserve-atime"));
        assert!(f.time_chosen("oa-store-ctime"));
        assert!(!f.time_chosen("oa-archive-time"));
        assert!(!f.time_chosen("format"));
    }

    #[test]
    fn presets_reject_invalid_active_numbers_before_insert_or_replacement() {
        let f = draft("zip", "Deflate64");
        for (key, value, label) in [
            ("qa-volume", "8589934592", "分卷大小"),
            ("qa-volume", "1.2", "分卷大小"),
            ("qa-threads", "0", "线程数"),
            ("qa-threads", "257", "线程数"),
            ("oa-word-size", "258", "字长或阶数"),
            ("oa-word-size", "2", "字长或阶数"),
        ] {
            let error = f
                .preset_parameters(|k| Value::from(if k == key { value } else { f.get(k) }))
                .unwrap_err();
            assert!(error.contains(label));
        }
        let p = f
            .preset_parameters(|k| {
                Value::from(match k {
                    "qa-volume" => "8589934591",
                    "qa-threads" => "256",
                    "oa-word-size" => "257",
                    _ => f.get(k),
                })
            })
            .unwrap();
        assert_eq!(p["oa-word-size"], "257");
        assert_eq!(p["qa-threads"], "256");
        assert_eq!(p["qa-volume"], "8589934591");
    }

    #[test]
    fn presets_omit_inactive_fields_even_if_they_still_have_values_in_the_editor() {
        let mut f = draft("7z", "PPMd");
        f.values.insert("oa-dictionary", "16".to_owned());
        f.values.insert("oa-solid", "false".to_owned());
        f.values.insert("oa-solid-block", "64".to_owned());
        f.flags.insert("oa-preserve-atime", true);
        let read = |k| {
            assert!(!matches!(k, "oa-dictionary" | "oa-solid-block"));
            if k == "oa-preserve-atime" {
                Value::Bool(f.checked(k))
            } else {
                Value::String(f.get(k).to_owned())
            }
        };
        let p = f.preset_parameters(read).unwrap();
        assert_eq!(p["oa-dictionary"], "");
        assert_eq!(p["oa-solid-block"], "");
        assert_eq!(p["oa-solid"], "false");
        assert_eq!(p["oa-preserve-atime"], true);
        assert_eq!(f.get("oa-dictionary"), "16");
        assert_eq!(f.get("oa-solid-block"), "64");
    }

    #[test]
    fn presets_skip_hidden_numbers_without_reading_credentials_or_paths() {
        let mut f = draft("iso", "");
        f.flags.insert("encrypt", true);
        f.values.insert("oa-word-size", "invalid".into());
        f.flags.insert("oa-preserve-atime", true);
        let p = f
            .preset_parameters(|k| {
                assert_eq!(k, "oa-test-after");
                Value::from(f.get(k))
            })
            .unwrap();
        assert_eq!(p.len(), PRESET_KEYS.len() + TIME_KEYS.len());
        for key in PRESET_KEYS.into_iter().chain(TIME_KEYS) {
            match key {
                "oa-test-after" => continue,
                "oa-preserve-atime" => assert_eq!(p[key], false),
                _ => assert_eq!(p[key], ""),
            }
        }
        assert_eq!(f.get("oa-word-size"), "invalid");
    }
}
