//! Whole-session options. The selected credential and recycle consent never
//! enter preferences or the crash journal.
use super::*;
use crate::batch::limits::{edit_gib, parse_gib};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Options,
    Limits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Setting {
    Smart,
    Recycle,
    RememberPassword,
    Open,
    Close,
    Remember,
}

pub(super) struct DeepForm {
    pub tab: Option<Tab>,
    pub smart: bool,
    pub recycle: bool,
    pub remember_password: bool,
    pub open_after: bool,
    pub close_after: bool,
    pub remember: bool,
    pub fields: [Entity<Field>; 6],
}

const NAMES: [&str; 6] = [
    "最大层数",
    "压缩包数",
    "累计文件数",
    "累计解码量 (GiB)",
    "保留空间 (GiB)",
    "恢复目录",
];

impl DeepForm {
    pub fn new(p: Preferences, t: Palette, cx: &mut App) -> Self {
        let s = p.deep_limits;
        let mut index = 0;
        let fields = [
            s.depth.to_string(),
            s.archives.to_string(),
            s.files.to_string(),
            edit_gib(s.bytes),
            edit_gib(s.reserve_bytes),
            s.recovery_directory.unwrap_or_default(),
        ]
        .map(|value| {
            let hint = if index == 5 {
                "默认使用本机应用数据目录"
            } else {
                NAMES[index]
            };
            index += 1;
            let f = Field::new(cx, value, hint, false, t);
            f.update(cx, |v, _| v.inline());
            f
        });
        Self {
            tab: None,
            smart: p.same_folder,
            recycle: false,
            remember_password: false,
            open_after: p.open_after,
            close_after: p.close_after,
            remember: false,
            fields,
        }
    }

    pub fn read(&self, policy: Policy, cx: &App) -> Result<DeepOptions, String> {
        let get = |i: usize| self.fields[i].read(cx).value().trim();
        let invalid = |index: usize| format!("请检查“{}”的数值。", NAMES[index]);
        let opts = DeepOptions {
            smart: self.smart,
            recycle_after: self.recycle,
            remember_password: self.remember_password,
            limits: Settings {
                depth: get(0).parse().map_err(|_| invalid(0))?,
                archives: get(1).parse().map_err(|_| invalid(1))?,
                files: get(2).parse().map_err(|_| invalid(2))?,
                bytes: parse_gib(get(3)).ok_or_else(|| invalid(3))?,
                reserve_bytes: parse_gib(get(4)).ok_or_else(|| invalid(4))?,
                recovery_directory: (!get(5).is_empty()).then(|| get(5).to_owned()),
                dedicated_output: false,
            },
        };
        opts.check(policy)?;
        Ok(opts)
    }

    pub fn toggle(&mut self, setting: Setting) {
        let value = match setting {
            Setting::Smart => &mut self.smart,
            Setting::Recycle => &mut self.recycle,
            Setting::RememberPassword => &mut self.remember_password,
            Setting::Open => &mut self.open_after,
            Setting::Close => &mut self.close_after,
            Setting::Remember => &mut self.remember,
        };
        *value = !*value;
    }

    pub fn save(&self, policy: Policy, cx: &mut App) {
        if !self.remember {
            return;
        }
        if let Ok(opts) = self.read(policy, cx) {
            cx.set_global(DeepPreferencesChanged {
                smart: opts.smart,
                limits: opts.limits,
                overwrite: match policy {
                    Policy::Rename => "rename",
                    Policy::Skip => "skip",
                    Policy::Overwrite | Policy::Error => "error",
                }
                .into(),
                open_after: self.open_after,
                close_after: self.close_after,
            });
        }
    }
}

impl BatchWindow {
    pub(super) fn advanced(&self) -> bool {
        self.deep_form.tab.is_some() && self.vault.is_none() && self.confirmation.is_none()
    }

    fn flag(
        &self,
        setting: Setting,
        text: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let action = Action::Toggle(setting);
        let t = self.t;
        row()
            .relative()
            .id(SharedString::from(format!("deep-{setting:?}")))
            .h(px(30.))
            .rounded(px(5.))
            .gap(px(8.))
            .px(px(4.))
            .border_1()
            .border_color(t.accent.opacity(0.))
            .cursor_pointer()
            .hover(move |s| s.bg(t.surface))
            .focus(move |s| s.border_color(t.accent))
            .child(checkbox(t, enabled))
            .child(label(
                text,
                if setting == Setting::Recycle && enabled {
                    t.red
                } else {
                    t.ink
                },
            ))
            .map(|button| {
                self.ax.control(
                    button,
                    text.into(),
                    action,
                    enabled,
                    accesskit::Role::CheckBox,
                    cx,
                )
            })
            .on_key_down(cx.listener(move |v, event: &KeyDownEvent, w, cx| {
                if matches!(event.keystroke.key.as_str(), "space" | "enter") {
                    cx.stop_propagation();
                    w.prevent_default();
                    if !event.is_held && !event.keystroke.modifiers.modified() {
                        v.act(action, w, cx)
                    }
                }
            }))
            .on_click(pointer_click(cx, move |v, _, w, cx| v.act(action, w, cx)))
    }

    pub(super) fn advanced_tabs(&self, cx: &mut Context<Self>) -> Div {
        let mut bar = row().px(px(22.)).gap(px(5.)).h(px(46.)).flex_none();
        for (tab, name) in [(Tab::Options, "解压选项"), (Tab::Limits, "资源上限")] {
            if tab == Tab::Limits
                && self.edit.is_none()
                && self.group().is_some_and(|g| g.pending.is_empty())
            {
                continue;
            }
            bar = bar.child(self.button(
                cx,
                Action::Settings(tab),
                "",
                name,
                if self.deep_form.tab == Some(tab) {
                    Kind::Active
                } else {
                    Kind::Plain
                },
            ));
        }
        bar
    }

    pub(super) fn advanced_body(&self, w: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.t;
        let form = &self.deep_form;
        let fresh = self.edit.is_some();
        let mut body = col()
            .flex_none()
            .w_full()
            .gap(px(12.))
            .py(px(17.))
            .px(px(22.));
        if form.tab == Some(Tab::Limits) {
            for range in [0..3, 3..5, 5..6] {
                if !fresh && range.start == 5 {
                    continue;
                }
                let mut line = row().w_full().items_end().gap(px(15.));
                for i in range {
                    let field = &form.fields[i];
                    let focused = field.read(cx).focused(w);
                    line = line.child(
                        col()
                            .flex_1()
                            .gap(px(5.))
                            .child(fixed_text(NAMES[i], t.secondary))
                            .child(
                                row()
                                    .relative()
                                    .h(px(34.))
                                    .w_full()
                                    .border_1()
                                    .border_color(if focused { t.accent } else { t.edge })
                                    .rounded(px(7.))
                                    .px(px(10.))
                                    .child(div().flex_1().min_w_0().child(field.clone()))
                                    .child(self.ax.target_as(
                                        NAMES[i].into(),
                                        Action::FocusOption(i),
                                        focused,
                                        accesskit::Role::TextInput,
                                    )),
                            ),
                    );
                }
                body = body.child(line);
            }
            body = body.child(
                row()
                    .gap(px(6.))
                    .child(sub("原包计第 1 层。内层文件及重试均计入累计用量。", t))
                    .child(space())
                    .when(fresh, |s| {
                        s.child(self.button(
                            cx,
                            Action::PickRecovery,
                            "folder",
                            "选择恢复目录",
                            Kind::Plain,
                        ))
                    }),
            );
        } else {
            let mut conflicts = row()
                .gap(px(6.))
                .child(label("同名文件", t.secondary).w(px(83.)));
            for (policy, name) in [
                (Policy::Error, "报错"),
                (Policy::Rename, "自动改名"),
                (Policy::Skip, "跳过"),
                (Policy::Overwrite, "确认替换"),
            ] {
                if self.edit == Some(Edit::Resume) && self.policy != policy {
                    continue;
                }
                conflicts = conflicts.child(self.button(
                    cx,
                    Action::Policy(policy),
                    "",
                    name,
                    if self.policy == policy {
                        Kind::Active
                    } else {
                        Kind::Plain
                    },
                ));
            }
            body = body.child(conflicts);
            if fresh {
                body = body.child(
                    row()
                        .gap(px(6.))
                        .child(label("原包密码", t.secondary).w(px(83.)))
                        .child(self.field(true, w, cx))
                        .child(self.button(cx, Action::Vault, "key", "密码本", Kind::Plain)),
                );
            }
            let mut toggles = row().gap(px(18.));
            if fresh {
                toggles = toggles.child(self.flag(Setting::Smart, "智能解压", form.smart, cx));
            }
            if fresh || self.group().is_some_and(|g| !g.pending.is_empty()) {
                toggles = toggles.child(self.flag(
                    Setting::RememberPassword,
                    "验证后保存密码",
                    form.remember_password,
                    cx,
                ));
            }
            if self.policy != Policy::Skip
                && (fresh || self.group().is_some_and(|g| g.recycle_pending))
            {
                toggles = toggles.child(self.flag(
                    Setting::Recycle,
                    "全部成功后回收原包",
                    form.recycle,
                    cx,
                ));
            }
            body = body
                .child(toggles)
                .child(divider(t))
                .child(
                    row()
                        .gap(px(18.))
                        .child(self.flag(Setting::Open, "完成后打开目录", form.open_after, cx))
                        .child(self.flag(Setting::Close, "完成后关闭窗口", form.close_after, cx))
                        .child(self.flag(Setting::Remember, "记住解压选项", form.remember, cx)),
                )
                .child(sub("替换授权、回收选择和密码不会随解压选项保存。", t));
        }
        let area = if form.tab == Some(Tab::Limits) {
            &self.limits_scroll
        } else {
            &self.options_scroll
        };
        area.wrap(
            "deep-advanced",
            div()
                .id("advanced-options")
                .w_full()
                .flex_1()
                .min_h_0()
                .child(body),
            t,
            cx,
        )
        .flex_1()
    }
}
