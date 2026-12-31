use super::*;

pub(super) struct Form {
    pub sheet: Sheet,
    pub fields: Vec<Entity<Field>>,
    pub error: String,
    pub technical: bool,
    pub focused: Option<usize>,
}

pub(super) enum Sheet {
    Details(String),
    Confirm(Box<transfer::Proposal>),
    Create {
        pane: usize,
        parent: String,
        directory: bool,
    },
    Credentials {
        index: usize,
        archive: Box<ArchiveLocation>,
        refresh: bool,
    },
    Link {
        source: String,
        directory: bool,
        kind: LinkKind,
    },
    Edit(Box<Editor>),
    Streams(streams::StreamList),
}

impl Sheet {
    pub fn requires_confirmation(&self) -> bool {
        matches!(self, Self::Confirm(_)) || matches!(self, Self::Edit(editor) if editor.clear)
    }
}

impl Form {
    pub fn value(&self, n: usize, cx: &App) -> String {
        self.fields[n].read(cx).value().to_owned()
    }

    pub fn listing(&self, panes: &[Pane; 2]) -> bool {
        matches!(&self.sheet,Sheet::Credentials{index,..} if panes[*index].pending)
    }
}

fn codepage(text: &str) -> Result<Option<u32>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let number = text
        .parse::<u32>()
        .ok()
        .filter(|v| (1..=65535).contains(v))
        .ok_or_else(|| "请输入 1–65535 的编码页编号，留空则自动识别。".to_string())?;
    Ok(Some(number))
}

impl Files {
    pub(super) fn show(
        &mut self,
        sheet: Sheet,
        values: Vec<(String, &'static str, bool)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.form_generation += 1;
        let generation = self.form_generation;
        let fields = values
            .into_iter()
            .enumerate()
            .map(|(n, (value, hint, secret))| {
                let field = Field::new(cx, value, hint, secret, self.t);
                cx.subscribe_in(&field, w, move |v, _, event, w, cx| {
                    if generation != v.form_generation || v.busy() {
                        return;
                    }
                    match event {
                        FieldEvent::Submit => v.form_command(FormCmd::Submit, w, cx),
                        FieldEvent::Escape
                            if n == 1
                                && matches!(
                                    &v.form,
                                    Some(Form {
                                        sheet: Sheet::Streams(_),
                                        ..
                                    })
                                ) =>
                        {
                            v.form_command(FormCmd::Stream(StreamCmd::CancelEdit), w, cx)
                        }
                        FieldEvent::Escape => v.dismiss(w, cx),
                        FieldEvent::Changed => {
                            let Some(form) = &mut v.form else {
                                return;
                            };
                            if let Sheet::Credentials { index, .. } = &form.sheet
                                && v.panes[*index].pending
                            {
                                v.panes[*index].next();
                                v.panes[*index].pending = false;
                            }
                            form.error.clear();
                            cx.notify();
                        }
                    }
                })
                .detach();
                field
            })
            .collect::<Vec<_>>();
        if let Some(first) = fields
            .first()
            .cloned()
            .filter(|_| !matches!(sheet, Sheet::Streams(_)))
        {
            cx.defer_in(w, move |v, w, cx| {
                if v.form_generation == generation {
                    first.update(cx, |f, c| f.focus(w, c, true));
                }
            });
        } else {
            w.focus(&self.focus);
        }
        self.form = Some(Form {
            sheet,
            fields,
            error: String::new(),
            technical: false,
            focused: None,
        });
        cx.notify();
    }

    pub(super) fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Some(mut form) = self.form.take() else {
            return;
        };
        match &mut form.sheet {
            Sheet::Credentials { index, .. } if self.panes[*index].pending => {
                self.panes[*index].next();
                self.panes[*index].pending = false;
            }
            Sheet::Edit(editor) if editor.link.can_edit => {
                let target = form.fields[0].read(cx).value().to_owned();
                self.keep_draft(editor, target);
            }
            _ => {}
        }
        if let Sheet::Confirm(plan) = form.sheet {
            cx.background_executor()
                .spawn(async move { drop(plan) })
                .detach();
        }
        self.form_generation += 1;
        self.focus_pane(self.active, w, cx);
    }

    pub(super) fn credentials(
        &mut self,
        index: usize,
        archive: ArchiveLocation,
        refresh: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let values = vec![
            (
                archive.password.clone().unwrap_or_default(),
                "压缩包密码",
                true,
            ),
            (
                archive
                    .codepage
                    .map(|cp| cp.to_string())
                    .unwrap_or_default(),
                "自动识别",
                false,
            ),
        ];
        self.active = index;
        self.show(
            Sheet::Credentials {
                index,
                archive: Box::new(archive),
                refresh,
            },
            values,
            w,
            cx,
        );
    }

    pub(super) fn create(
        &mut self,
        i: usize,
        directory: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.panes[i]
            .ready()
            .ok()
            .and_then(Place::local)
            .filter(|b| !b.path().is_empty())
        else {
            return self.error("请先进入一个本地文件夹。", cx);
        };
        self.show(
            Sheet::Create {
                pane: i,
                parent: view.path().to_owned(),
                directory,
            },
            vec![(String::new(), "请输入名称", false)],
            w,
            cx,
        );
    }

    pub(super) fn new_link(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.panes[i].ready().ok().and_then(Place::single_local) else {
            return self.error("请选择一个普通本地文件或文件夹。", cx);
        };
        let kind = if entry.is_dir {
            LinkKind::SymbolicDirectory
        } else {
            LinkKind::Hard
        };
        let fields = vec![
            (format!("{}.link", entry.name), "链接名称", false),
            (self.target_directory(i), "创建位置", false),
            (entry.path.clone(), "目标目录路径", false),
            ("".into(), "/home/user/file 或 ../relative", false),
        ];
        self.show(
            Sheet::Link {
                source: entry.path.clone(),
                directory: entry.is_dir,
                kind,
            },
            fields,
            w,
            cx,
        );
    }

    pub(super) fn form_command(
        &mut self,
        command: FormCmd,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        let Some(form) = &mut self.form else {
            return;
        };
        if form.listing(&self.panes) {
            return;
        }
        match command {
            FormCmd::Technical => form.technical = !form.technical,
            FormCmd::Pick(n) => self.choose(None, Some(n), false, w, cx),
            FormCmd::Focus(n) => {
                if let Some(field) = form.fields.get(n) {
                    field.update(cx, |f, c| f.focus(w, c, true));
                }
            }
            FormCmd::Encoding(cp) => {
                if matches!(form.sheet, Sheet::Credentials { .. }) {
                    form.fields[1].update(cx, |f, c| f.set(cp, c));
                    form.error.clear();
                }
            }
            FormCmd::LinkKind(selected) => {
                if let Sheet::Link { kind, .. } = &mut form.sheet {
                    *kind = selected;
                    form.error.clear();
                }
            }
            FormCmd::Clear(value) => {
                if let Sheet::Edit(editor) = &mut form.sheet
                    && editor.link.can_edit
                {
                    editor.clear = value;
                    form.error.clear();
                    w.focus(&self.focus);
                }
            }
            FormCmd::LoadDraft => {
                if let Sheet::Edit(editor) = &mut form.sheet
                    && let Some(field) = form.fields.first()
                    && let Some(target) = editor.load(field.read(cx).value())
                {
                    field.update(cx, |f, c| {
                        f.set(target, c);
                        f.focus(w, c, true);
                    });
                    form.error.clear();
                }
            }
            FormCmd::Reload => {
                if let Sheet::Edit(editor) = &form.sheet {
                    let path = editor.link.path.clone();
                    self.reload_link(path, w, cx);
                }
            }
            FormCmd::Stream(command) => self.stream_command(command, w, cx),
            // A field submit or a late key event must never double as
            // explicit approval of a newly displayed destructive action.
            FormCmd::Submit if !form.sheet.requires_confirmation() => self.submit(w, cx),
            FormCmd::Confirm if form.sheet.requires_confirmation() => self.submit(w, cx),
            FormCmd::Submit | FormCmd::Confirm => {}
        }
        cx.notify();
    }

    fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.form else {
            return;
        };
        let (request, intent, label) = match &form.sheet {
            Sheet::Details(_) => return self.dismiss(w, cx),
            Sheet::Confirm(plan) => return self.transfer(plan.moving, true, w, cx),
            Sheet::Create {
                pane,
                parent,
                directory,
            } => {
                let name = form.value(0, cx);
                (
                    workspace::create_item(parent, &name, *directory),
                    Intent::Created {
                        folder: parent.clone(),
                        name,
                        object: receipt::Creation::Item {
                            pane: *pane,
                            directory: *directory,
                        },
                    },
                    if *directory {
                        "新建文件夹"
                    } else {
                        "新建文件"
                    },
                )
            }
            Sheet::Credentials {
                index,
                archive,
                refresh,
            } => {
                let mut next = archive.as_ref().clone();
                next.codepage = match codepage(&form.value(1, cx)) {
                    Ok(cp) => cp,
                    Err(e) => return self.error(e, cx),
                };
                let password = form.value(0, cx);
                next.password = (!password.is_empty()).then_some(password);
                return self.list_archive(*index, next, *refresh, w, cx);
            }
            Sheet::Link { source, kind, .. } => {
                let target = match kind {
                    LinkKind::Junction => form.value(2, cx),
                    LinkKind::Wsl => form.value(3, cx),
                    _ => source.clone(),
                };
                let folder = form.value(1, cx);
                let name = form.value(0, cx);
                (
                    workspace::create_link(&target, &folder, &name, *kind),
                    Intent::Created {
                        folder,
                        name,
                        object: receipt::Creation::Link {
                            kind: *kind,
                            target,
                        },
                    },
                    "创建链接",
                )
            }
            Sheet::Edit(editor) => {
                let link = &editor.link;
                if !link.can_edit {
                    return self.dismiss(w, cx);
                }
                let target = form.value(0, cx);
                if !editor.can_submit(&target) {
                    return;
                }
                let change = if editor.clear {
                    workspace::LinkChange::ClearConfirmed
                } else {
                    workspace::LinkChange::Update(&target)
                };
                (
                    workspace::edit_link(link, change),
                    Intent::Edited {
                        path: link.path.clone(),
                        receipt: Box::new(link.receipt.clone()),
                        clear: editor.clear,
                    },
                    if editor.clear {
                        "清除链接数据"
                    } else {
                        "修改链接目标"
                    },
                )
            }
            Sheet::Streams(_) => return self.export(w, cx),
        };
        match request {
            Ok(request) => self.start(request, intent, label, w, cx),
            Err(error) => self.error(error, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Sheet, codepage};

    #[test]
    fn move_and_overwrite_are_never_default_form_submits() {
        use super::super::{Arc, ArchiveLocation, Browser, Place, transfer::Proposal};
        let empty = Place::Archive(ArchiveLocation {
            lease: None,
            browser: Browser::new(Arc::new(vec![])),
            path: String::new(),
            display_path: String::new(),
            password: None,
            codepage: None,
            revision: None,
            editable: false,
        });
        for moving in [false, true] {
            let confirmation = Sheet::Confirm(Box::new(Proposal {
                index: 0,
                epochs: [0; 2],
                source: empty.clone(),
                target: empty.clone(),
                action: "确认操作",
                moving,
                policy: if moving { "error" } else { "overwrite" },
                reviewed: None,
                inputs: None,
            }));
            assert!(confirmation.requires_confirmation());
        }
        let create = Sheet::Create {
            pane: 0,
            parent: "target".into(),
            directory: true,
        };
        assert!(!create.requires_confirmation());
    }

    #[test]
    fn codepage_is_optional_but_never_silently_replaced() {
        assert_eq!(codepage(" ").unwrap(), None);
        assert_eq!(codepage(" 65001 ").unwrap(), Some(65001));
        for invalid in ["0", "-1", "650.01", "gbk", "65536", "65535a"] {
            assert!(codepage(invalid).is_err());
        }
    }
}
