use super::*;
use transfer::conflict_label;

fn link_kind(kind: LinkKind) -> &'static str {
    match kind {
        LinkKind::Hard => "硬链接",
        LinkKind::SymbolicFile => "文件符号链接",
        LinkKind::SymbolicDirectory => "目录符号链接",
        LinkKind::Junction => "目录联接点",
        LinkKind::Wsl => "WSL 链接",
    }
}

impl Files {
    pub(super) fn note(&self, text: &str) -> Div {
        div()
            .w_full()
            .text_color(self.t.muted)
            .text_size(px(12.))
            .line_height(px(18.))
            .child(caption(text))
    }

    pub(super) fn description(&self, text: &str) -> Div {
        let text = caption(text);
        div()
            .relative()
            .w_full()
            .text_color(self.t.secondary)
            .child(text.clone())
            .child(self.ax.text(text, accesskit::Role::Label))
    }

    pub(super) fn form_field(&self, form: &Form, n: usize, name: &'static str) -> Div {
        col().gap(px(5.)).flex_none().child(self.note(name)).child(
            row()
                .w_full()
                .relative()
                .child(form.fields[n].clone())
                .child(self.ax.target_as(
                    name.to_owned(),
                    Action::Form(FormCmd::Focus(n)),
                    form.focused == Some(n),
                    if n == 0 && matches!(&form.sheet, Sheet::Credentials { .. }) {
                        accesskit::Role::PasswordInput
                    } else {
                        accesskit::Role::TextInput
                    },
                )),
        )
    }

    pub(super) fn picker_field(
        &self,
        form: &Form,
        n: usize,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        row()
            .gap(px(10.))
            .items_end()
            .child(self.form_field(form, n, name).flex_auto())
            .child(self.button(
                cx,
                Action::Form(FormCmd::Pick(n)),
                "open",
                "浏览",
                Kind::Subtle,
            ))
    }

    fn credential_fields(
        &self,
        form: &Form,
        archive: &ArchiveLocation,
        cx: &mut Context<Self>,
    ) -> Div {
        let codepage = form.value(1, cx);
        let mut presets = row().flex_wrap().gap(px(3.));
        for (cp, name) in [
            ("", "自动"),
            ("65001", "UTF-8"),
            ("936", "简体中文"),
            ("950", "繁体中文"),
            ("932", "日文"),
            ("949", "韩文"),
            ("1252", "西欧"),
        ] {
            let kind = if cp == codepage.trim() {
                Kind::Active
            } else {
                Kind::Plain
            };
            presets = presets.child(
                self.button(cx, Action::Form(FormCmd::Encoding(cp)), "", name, kind)
                    .h(px(28.))
                    .px(px(7.)),
            );
        }
        col()
            .gap(px(12.))
            .child(self.description(archive.label()))
            .child(self.form_field(form, 0, "压缩包密码"))
            .child(self.form_field(form, 1, "文件名编码页"))
            .child(presets)
            .child(self.note("更改后会重新读取此压缩包。"))
    }

    fn link_fields(
        &self,
        form: &Form,
        source: &str,
        directory: bool,
        kind: LinkKind,
        cx: &mut Context<Self>,
    ) -> Div {
        let options = if directory {
            [
                LinkKind::SymbolicDirectory,
                LinkKind::Junction,
                LinkKind::Wsl,
            ]
        } else {
            [LinkKind::Hard, LinkKind::SymbolicFile, LinkKind::Wsl]
        };
        let mut group = row().gap(px(6.));
        for opt in options {
            group = group.child(self.button(
                cx,
                Action::Form(FormCmd::LinkKind(opt)),
                "",
                link_kind(opt),
                if opt == kind {
                    Kind::Active
                } else {
                    Kind::Plain
                },
            ));
        }
        let note = match kind {
            LinkKind::Hard => "两个名称共享同一文件内容，修改一处会影响另一处。",
            LinkKind::Junction => "目录联接点可指向尚不存在的目录，无需符号链接创建权限。",
            LinkKind::Wsl => "链接保存 Linux 路径，供 WSL 使用。",
            _ => "符号链接指向现有目标，创建时需具备相应权限。",
        };
        let path = format!(
            "{}\\{}",
            form.value(1, cx).trim_end_matches(['\\', '/']),
            form.value(0, cx)
        );
        col()
            .gap(px(10.))
            .child(self.description(source))
            .child(group)
            .when(kind == LinkKind::Junction, |c| {
                c.child(self.form_field(form, 2, "目标目录路径"))
            })
            .when(kind == LinkKind::Wsl, |c| {
                c.child(self.form_field(form, 3, "WSL 目标路径"))
            })
            .child(self.picker_field(form, 1, "创建位置", cx))
            .child(self.form_field(form, 0, "新链接名称"))
            .child(self.note(&path))
            .child(self.description(note))
            .child(self.note("仅创建新项目，同名项目会保留。"))
    }

    fn edit_fields(&self, form: &Form, editor: &Editor, cx: &mut Context<Self>) -> Div {
        let t = self.t;
        let link = &editor.link;
        let mut content = col()
            .gap(px(10.))
            .child(
                row()
                    .gap(px(8.))
                    .child(label(link_kind(link.kind), t.accent))
                    .when(link.relative, |r| r.child(sub("相对路径", t)))
                    .child(space())
                    .child(self.button(
                        cx,
                        Action::Form(FormCmd::Reload),
                        "refresh",
                        "重新读取",
                        Kind::Plain,
                    )),
            )
            .child(self.description(&link.path))
            .child(self.description(&format!("当前实际目标  {}", link.target)));
        if !link.print_target.is_empty() && link.print_target != link.target {
            content = content.child(self.description(&format!("显示名称  {}", link.print_target)));
        }
        if !link.can_edit {
            content = content.child(
                self.description(link.edit_reason.as_deref().unwrap_or("此链接只支持查看。")),
            );
        } else if editor.clear {
            content = content.child(
                self.description("清除后将恢复为普通文件或文件夹，原项目和数据会保留。")
                    .text_color(t.red),
            );
        } else {
            if let Some(note) = editor.offer_note(form.fields[0].read(cx).value()) {
                content = content.child(
                    row()
                        .gap(px(8.))
                        .child(self.description(note).flex_1())
                        .child(self.button(
                            cx,
                            Action::Form(FormCmd::LoadDraft),
                            "",
                            "载入旧草稿",
                            Kind::Subtle,
                        )),
                );
            }
            let rule = if link.kind == LinkKind::Wsl {
                "WSL 目标按 Linux 路径原样保存。"
            } else if link.relative {
                "保留相对路径，不能包含盘符或从根目录开始。"
            } else {
                "请输入本地绝对路径，目标可以尚不存在。"
            };
            content = content
                .child(self.form_field(form, 0, "目标路径"))
                .child(self.note(rule))
                .child(row().child(self.button(
                    cx,
                    Action::Form(FormCmd::Clear(true)),
                    "trash",
                    "清除链接数据…",
                    Kind::Danger,
                )));
        }
        content
    }

    pub(super) fn draw_sheet(&self, form: &Form, cx: &mut Context<Self>) -> Stateful<Div> {
        // Pending accessibility actions cannot confirm a different dialog.
        self.ax.scope(2 + self.form_generation);
        let t = self.t;
        let (heading, body, submit, destructive) = match &form.sheet {
            Sheet::Details(text) => {
                let mut body = col().gap(px(4.));
                for line in text.lines() {
                    body = body.child(self.description(line));
                }
                ("操作详情", body, "", false)
            }
            Sheet::Confirm(plan) => {
                let from = plan.source.address();
                let to = plan.target.address();
                let count = plan.source.selected_count();
                let overwrite = plan.policy == "overwrite";
                let mut body = col()
                    .gap(px(9.))
                    .child(self.description(&format!("来源  {from}")))
                    .child(self.description(&format!("目标  {to}")))
                    .child(self.description(&format!(
                        "共 {count} 项，同名时{}",
                        conflict_label(plan.policy)
                    )));
                if let Some(name) = plan.source.single_selection_name() {
                    body = body.child(self.description(&format!("项目  {name}")));
                }
                if plan.moving {
                    body = body.child(
                        self.description("移动会移除已成功迁移的来源项目，请确认目标位置。"),
                    );
                }
                if overwrite {
                    let warning = match &plan.reviewed {
                        Some(review) if review.merges() > 0 => format!(
                            "将合并 {} 个文件夹，替换 {} 个同名文件。",
                            review.merges(),
                            review.replacements()
                        ),
                        Some(review) if review.replacements() == 0 => {
                            "当前没有同名文件。后来出现的文件会保留。".to_owned()
                        }
                        Some(review) => format!("将替换 {} 个同名文件。", review.replacements()),
                        None => "目标位置的同名文件将被替换。".to_owned(),
                    };
                    let color = if plan
                        .reviewed
                        .as_ref()
                        .is_some_and(|r| r.replacements() == 0)
                    {
                        t.secondary
                    } else {
                        t.red
                    };
                    body = body.child(self.description(&warning).text_color(color));
                }
                (
                    plan.action,
                    body,
                    if plan.moving {
                        "确认移动"
                    } else if !overwrite
                        || plan
                            .reviewed
                            .as_ref()
                            .is_some_and(|r| r.replacements() == 0)
                    {
                        "确认复制"
                    } else {
                        "确认替换"
                    },
                    overwrite && plan.reviewed.as_ref().is_none_or(|r| r.replacements() != 0),
                )
            }
            Sheet::Create {
                parent, directory, ..
            } => (
                if *directory {
                    "新建文件夹"
                } else {
                    "新建文件"
                },
                col()
                    .gap(px(10.))
                    .child(self.description(parent))
                    .child(self.form_field(
                        form,
                        0,
                        if *directory {
                            "文件夹名称"
                        } else {
                            "文件名称"
                        },
                    )),
                "创建",
                false,
            ),
            Sheet::Credentials { archive, .. } => (
                "密码与文件名编码",
                self.credential_fields(form, archive, cx),
                "重新读取",
                false,
            ),
            Sheet::Link {
                source,
                directory,
                kind,
            } => (
                "创建链接",
                self.link_fields(form, source, *directory, *kind, cx),
                "创建链接",
                false,
            ),
            Sheet::Edit(editor) => (
                "查看或编辑链接",
                self.edit_fields(form, editor, cx),
                if editor.clear {
                    "确认清除"
                } else if form
                    .fields
                    .first()
                    .is_some_and(|field| editor.can_submit(field.read(cx).value()))
                {
                    "保存目标"
                } else {
                    ""
                },
                editor.clear,
            ),
            Sheet::Streams(list) => (
                "附加数据流",
                self.stream_sheet(form, list, cx),
                if list.can_export() {
                    "导出选中项"
                } else {
                    ""
                },
                false,
            ),
        };
        let wide = matches!(form.sheet, Sheet::Streams(_));
        let clearing = matches!(&form.sheet, Sheet::Edit(editor) if editor.clear);
        let mut footer = row().gap(px(9.)).justify_end().flex_none();
        if self.running.is_some() {
            footer = footer.child(self.progress(cx));
        } else if self.choosing {
            footer = footer.child(sub("请稍候…", t));
        } else {
            let dismiss = if clearing {
                Action::Form(FormCmd::Clear(false))
            } else {
                Action::Dismiss
            };
            if form.listing(&self.panes) {
                footer = footer.child(sub("正在读取…", t)).child(self.button(
                    cx,
                    Action::Dismiss,
                    "",
                    "取消读取",
                    Kind::Subtle,
                ));
            } else {
                footer = footer.child(self.button(
                    cx,
                    dismiss,
                    "",
                    if submit.is_empty() {
                        "关闭"
                    } else if clearing {
                        "返回"
                    } else {
                        "取消"
                    },
                    Kind::Subtle,
                ));
                if !submit.is_empty() {
                    footer = footer.child(self.button(
                        cx,
                        Action::Form(if form.sheet.requires_confirmation() {
                            FormCmd::Confirm
                        } else {
                            FormCmd::Submit
                        }),
                        "",
                        submit,
                        if destructive {
                            Kind::ConfirmDelete
                        } else {
                            Kind::Primary
                        },
                    ));
                }
            }
        }
        let mut body = body.w_full().flex_none();
        if !form.error.is_empty() {
            let guidance = if matches!(&form.sheet, Sheet::Create { .. }) {
                receipt::creation_guidance(&form.error)
            } else {
                None
            };
            let (text, detail) = match guidance {
                Some((title, raw)) => (title, Some(raw)),
                None => (messages::diagnostic(&form.error), None),
            };
            body = body.child(
                div()
                    .relative()
                    .mt(px(9.))
                    .text_color(t.red)
                    .child(text.clone())
                    .child(self.ax.text(text, accesskit::Role::Alert)),
            );
            if let Some(raw) = detail {
                body = body.child(row().child(self.button(
                    cx,
                    Action::Form(FormCmd::Technical),
                    if form.technical { "down" } else { "right" },
                    if form.technical {
                        "收起技术信息"
                    } else {
                        "技术信息"
                    },
                    Kind::Plain,
                )));
                if form.technical {
                    body = body.child(self.description(&messages::diagnostic(raw)));
                }
            }
        }
        let modal = col()
            .id("sheet")
            .w(px(if wide {
                (self.width - 64.).min(828.)
            } else {
                528.
            }))
            .max_h(px((self.height - render::TITLE_HEIGHT - 24.).max(300.)))
            .px(px(24.))
            .py(px(20.))
            .gap(px(18.))
            .rounded(px(14.))
            .bg(t.bg)
            .when(!t.high_contrast, |e| e.shadow_lg())
            .when(t.high_contrast, |e| e.border_2().border_color(t.ink))
            .occlude()
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .text_color(t.ink)
                    .text_size(px(19.))
                    .line_height(px(27.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .relative()
                    .child(heading)
                    .child(self.ax.text(heading.to_owned(), accesskit::Role::Heading)),
            )
            .child(
                col()
                    .id(("sheet-scroll", self.form_generation as usize))
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(footer);
        row()
            .id("sheet-overlay")
            .absolute()
            .inset_0()
            .top(px(render::TITLE_HEIGHT))
            .bg(rgba(0x0a112849))
            .occlude()
            .justify_center()
            .child(modal)
    }
}
