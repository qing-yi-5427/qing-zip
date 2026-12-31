use super::*;

impl Work {
    pub(crate) fn settings(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.t;
        let p = &self.prefs;
        let section = |name: &'static str| {
            col()
                .flex_none()
                .mt(px(18.))
                .gap(px(8.))
                .child(fixed_text(name, t.accent).font_weight(FontWeight::SEMIBOLD))
                .child(divider(t))
        };
        let stacked = self.body_width() < 474.;
        let line = |name: &'static str| {
            row()
                .w_full()
                .flex_none()
                .min_h(px(46.))
                .gap(px(3.))
                .flex_wrap()
                .when(stacked, |row| row.py(px(6.)).gap_y(px(5.)))
                .child(
                    label(name, t.ink)
                        .flex_none()
                        .w(px(145.))
                        .when(stacked, |label| label.w_full().text_color(t.secondary)),
                )
        };
        let choices = |name: &'static str,
                       id: &'static str,
                       options: &[(&'static str, &'static str)],
                       value: &str,
                       cx: &mut Context<Self>| {
            let mut group = line(name);
            for &(key, text) in options {
                group = group.child(self.button(
                    cx,
                    Action::Set(id, key.into()),
                    "",
                    text,
                    if value == key {
                        Kind::Active
                    } else {
                        Kind::Plain
                    },
                ));
            }
            group
        };
        let pref = |id: &'static str, text: &'static str, checked: bool, cx: &mut Context<Self>| {
            let button = control(t, id, "", "", Kind::Plain)
                .w_full()
                .h(px(40.))
                .rounded(px(6.))
                .justify_start()
                .gap(px(10.))
                .px(px(3.))
                .child(checkbox(t, checked))
                .child(label(text, t.ink));
            if !self.scope_active(0) {
                return button;
            }
            let action = Action::Pref(id);
            let button = self.button_keys(button, action.clone(), cx);
            self.ax
                .control(
                    button,
                    text.to_owned(),
                    action,
                    checked,
                    accesskit::Role::CheckBox,
                    cx,
                )
                .on_click(pointer_click(cx, move |v, _, w, cx| {
                    if v.scope_active(0) && v.page == Page::Settings {
                        v.act(Action::Pref(id), w, cx)
                    }
                }))
        };
        let link = |a: Action, name: &'static str, symbol: &'static str, cx: &mut Context<Self>| {
            self.plain(cx, a, symbol, name)
                .justify_start()
                .h(px(42.))
                .px(px(4.))
                .gap(px(10.))
                .child(space())
                .child(icon("right", 14., t.muted))
        };
        let mut themes = line("外观");
        for (name, symbol, key) in [
            ("跟随系统", "display", Scheme::System),
            ("浅色", "sun", Scheme::Light),
            ("深色", "moon", Scheme::Dark),
        ] {
            themes = themes.child(self.button(
                cx,
                Action::Theme(key),
                symbol,
                name,
                if key == p.theme {
                    Kind::Active
                } else {
                    Kind::Plain
                },
            ));
        }
        let mut sheet = col()
            .max_w(px(720.))
            .w_full()
            .flex_none()
            .gap(px(2.))
            .child(title("设置", t))
            .when_some(self.settings_problem.as_ref(), |sheet, problem| {
                let note = "当前配置只读。此处的偏好调整仅在本次使用时生效。";
                sheet
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .w_full()
                            .mt(px(7.))
                            .text_color(t.gold)
                            .child(self.ax.text(problem.clone(), accesskit::Role::Label))
                            .child(problem.clone()),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .w_full()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child(self.ax.text(note.into(), accesskit::Role::Status))
                            .child(note),
                    )
            })
            .child(section("界面"))
            .when(t.high_contrast, |e| {
                e.child(sub(
                    "Windows 高对比度已开启。关闭后将恢复下方的主题和材质。",
                    t,
                ))
            })
            .child(themes)
            .child(choices(
                "窗口材质",
                "material",
                &[("solid", "纯色"), ("mica", "云母"), ("acrylic", "亚克力")],
                &p.material,
                cx,
            ))
            .child(choices(
                "列表间距",
                "density",
                &[("relaxed", "舒适"), ("compact", "紧凑")],
                &p.density,
                cx,
            ))
            .child(choices(
                "工具栏",
                "toolbar",
                &[
                    ("standard", "标准"),
                    ("small", "小图标"),
                    ("large", "宽松"),
                    ("hidden", "隐藏"),
                ],
                &p.toolbar,
                cx,
            ))
            .child(pref("tree", "显示压缩包侧栏", p.tree, cx))
            .child(pref("status", "显示状态栏", p.status, cx))
            .child(pref("motion", "减少动态效果", p.reduce_motion, cx))
            .child(link(Action::Columns, "详细信息列", "list", cx))
            .child(section("解压"))
            .child(choices(
                "遇到同名文件",
                "overwrite",
                &[("error", "停止"), ("skip", "跳过"), ("rename", "自动改名")],
                &p.overwrite,
                cx,
            ))
            .child(pref("same", "默认使用智能解压", p.same_folder, cx))
            .child(pref("open", "完成后打开结果位置", p.open_after, cx))
            .child(pref("close", "完成后关闭窗口", p.close_after, cx))
            .child(pref("deep", "默认使用深度解压", p.deep_extract, cx))
            .child(link(Action::Tool("limits"), "深度解压限制", "settings", cx))
            .child(section("文件与隐私"))
            .child(pref(
                "access",
                "添加文件时保留来源访问时间",
                p.add_preserve,
                cx,
            ))
            .child(pref("remember", "解压成功后保存用过的密码", p.remember, cx))
            .child(link(Action::Tool("vault"), "密码本", "lock", cx))
            .child(link(Action::Tool("profiles"), "压缩预设", "create", cx))
            .child(link(Action::Tool("editor"), "外部编辑器", "edit", cx));
        if !p.editor.is_empty() {
            sheet = sheet.child(sub(caption(&p.editor), t));
        }
        sheet = sheet
            .child(section("Windows 集成"))
            .child(link(
                Action::Tool("shell"),
                "资源管理器右键菜单",
                "menu",
                cx,
            ))
            .child(link(
                Action::Tool("associations"),
                "文件关联与默认应用",
                "archive",
                cx,
            ))
            .child(section("qing-zip"))
            .child(link(Action::CheckUpdate, "检查更新", "refresh", cx))
            .child(link(Action::Help, "使用说明", "doc", cx))
            .child(link(Action::About, "关于与开源许可", "info", cx))
            .child(
                sub(
                    format!("qing-zip {}    ·    Windows x64", qing_zip::VERSION),
                    t,
                )
                .pt(px(10.)),
            );
        let content = col()
            .id("preferences")
            .size_full()
            .overflow_y_scroll()
            .items_center()
            .p(px(if stacked { 18. } else { 32. }))
            .child(sheet);
        self.settings_scroll
            .wrap("settings-area", content, t, cx)
            .flex_1()
    }
    fn save_setting(&mut self, name: &str, cx: &mut Context<Self>) {
        // As with a batch preference, a deliberate choice here supersedes
        // the defaults from an earlier extraction still running in a tab.
        if changes_extraction_defaults(name) {
            self.last_extraction_choice = self.id();
        }
        self.save();
        cx.notify();
    }
    pub(crate) fn preference(&mut self, name: &str, cx: &mut Context<Self>) {
        let p = &mut self.prefs;
        let opt = match name {
            "tree" => &mut p.tree,
            "status" => &mut p.status,
            "motion" => &mut p.reduce_motion,
            "same" => &mut p.same_folder,
            "open" => &mut p.open_after,
            "close" => &mut p.close_after,
            "deep" => &mut p.deep_extract,
            "access" => &mut p.add_preserve,
            "remember" => &mut p.remember,
            "fit" => &mut p.fit_columns,
            _ => return,
        };
        *opt = !*opt;
        if name == "access" {
            qing_zip::preferences::set_add_preserve(*opt, cx);
        }
        self.save_setting(name, cx);
    }
    pub(crate) fn set_preference(&mut self, name: &str, value: String, cx: &mut Context<Self>) {
        let p = &mut self.prefs;
        match name {
            "material" => {
                let _ = desktop::appearance::set_appearance(
                    self.hwnd,
                    self.t.dark,
                    self.t.material(&value),
                );
                p.material = value;
                publish_appearance(p, cx);
            }
            "toolbar" => p.toolbar = value,
            "density" => p.density = value,
            "overwrite" => p.overwrite = value,
            _ => return,
        }
        self.save_setting(name, cx);
    }
}

fn changes_extraction_defaults(name: &str) -> bool {
    matches!(name, "same" | "open" | "close" | "deep" | "overwrite")
}

#[cfg(test)]
mod tests {
    use super::changes_extraction_defaults;

    #[test]
    fn only_controls_shared_with_extraction_advance_the_choice_order() {
        for key in ["same", "open", "close", "deep", "overwrite"] {
            assert!(changes_extraction_defaults(key), "{key}");
        }
        for key in [
            "tree", "status", "motion", "access", "remember", "fit", "material", "toolbar",
            "density",
        ] {
            assert!(!changes_extraction_defaults(key), "{key}");
        }
    }
}
