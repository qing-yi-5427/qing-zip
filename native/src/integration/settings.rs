use super::*;
use qing_desktop::associations::{self, settings::AssociationSnapshot};

enum Outcome {
    Menus(MenuRows, bool),
    Formats(AssociationSnapshot, bool),
    Editor(Option<String>),
    EditorResult { current: String, saved: bool },
    Windows,
}

fn read_menus() -> MenuRows {
    // A single read binds the quick verb and its displayed source disposition.
    let quick = associations::settings::menu_state(Menu::Quick);
    MENUS
        .into_iter()
        .map(|menu| {
            let state = match menu {
                Menu::Quick => quick.clone(),
                Menu::KeepInitial => quick.clone().and_then(|q| {
                    Ok(MenuState {
                        previous_copy: q.previous_copy,
                        enabled: q.paired.ok_or("未能读取原包保留设置。")?,
                        paired: Some(q.enabled),
                    })
                }),
                _ => associations::settings::menu_state(menu),
            };
            (menu, state)
        })
        .collect()
}

impl Integration {
    fn run(
        &mut self,
        title: &'static str,
        w: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<Outcome, String> + Send + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(title);
        self.generation = self.generation.wrapping_add(1);
        self.notice.clear();
        self.problem = false;
        let result = cx.background_executor().spawn(async move {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or_else(|_| Err("Windows 设置操作中断，请刷新状态后检查。".into()))
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = result.await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.busy = None;
                v.generation = v.generation.wrapping_add(1);
                match result {
                    Ok(outcome) => v.finish(outcome, w, cx),
                    Err(error) => {
                        v.problem = true;
                        v.notice = error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish(&mut self, outcome: Outcome, w: &mut Window, cx: &mut Context<Self>) {
        match outcome {
            Outcome::Menus(statuses, changed) => {
                let errors = statuses
                    .iter()
                    .filter_map(|(menu, state)| {
                        state
                            .as_ref()
                            .err()
                            .map(|e| format!("{}  {e}", menu_title(*menu)))
                    })
                    .collect::<Vec<_>>();
                self.menus = statuses;
                if !errors.is_empty() {
                    self.problem = true;
                    self.notice = errors.join("    ");
                } else if changed {
                    self.notice = "已更新当前用户的右键设置。".into();
                }
            }
            Outcome::Formats(snapshot, changed) => {
                self.catalog.revision = Some(snapshot.revision);
                self.catalog.previous_copy = snapshot.previous_copy;
                self.catalog.replace(snapshot.items, !changed);
                self.cursor = self
                    .cursor
                    .min(self.catalog.filtered.len().saturating_sub(1));
                if changed {
                    self.notice = "已保存打开方式，默认应用仍由 Windows 管理。".into();
                }
            }
            Outcome::Windows => self.notice = "在 Windows 中完成选择后，请刷新状态。".into(),
            Outcome::Editor(path) => {
                if let Some(path) = path {
                    self.editor = path;
                    w.focus(&self.root);
                }
            }
            Outcome::EditorResult { current, saved } => {
                if saved {
                    self.notice = "已更新外部编辑器。".into();
                } else {
                    let name = if current.is_empty() {
                        "Windows 记事本".to_owned()
                    } else {
                        caption(&current)
                    };
                    self.problem = true;
                    self.notice =
                        format!("其他窗口已将编辑器改为“{name}”。未保存本次选择，请核对后重试。");
                }
                self.original_editor = current.clone();
                cx.set_global(EditorChanged(current));
            }
        }
    }

    pub(super) fn refresh(&mut self, w: &Window, cx: &mut Context<Self>) {
        if self.isolated {
            return;
        }
        match self.section {
            Section::Shell => self.run("正在读取右键设置…", w, cx, || {
                Ok(Outcome::Menus(read_menus(), false))
            }),
            Section::Associations => self.run("正在读取文件关联…", w, cx, || {
                associations::settings::associations().map(|s| Outcome::Formats(s, false))
            }),
            Section::Editor => {}
        }
    }
    pub(super) fn default_apps(&mut self, w: &Window, cx: &mut Context<Self>) {
        if !self.isolated {
            self.run("正在打开 Windows 默认应用…", w, cx, || {
                if preferences::isolated() {
                    return Err("隔离运行中不打开系统设置。".into());
                }
                associations::open_default_apps()?;
                Ok(Outcome::Windows)
            });
        }
    }
    pub(super) fn change(&mut self, review: Review, w: &mut Window, cx: &mut Context<Self>) {
        match review {
            Review::Close => w.remove_window(),
            _ if self.isolated => {
                self.problem = true;
                self.notice = "隔离运行时未连接 Windows 设置。".into();
            }
            Review::Menu(menu, reviewed) => {
                self.run("正在更新右键设置…", w, cx, move || {
                    associations::settings::toggle_menu(menu, reviewed)?;
                    Ok(Outcome::Menus(read_menus(), true))
                })
            }
            Review::Associations(changes) => {
                self.run("正在更新打开方式…", w, cx, move || {
                    associations::settings::save_associations(
                        changes.revision.ok_or("请先刷新文件关联状态。")?,
                        changes.previous,
                        changes.next,
                        changes.repair,
                    )
                    .map(|s| Outcome::Formats(s, true))
                })
            }
        }
    }

    pub(super) fn pick_editor(&mut self, w: &Window, cx: &mut Context<Self>) {
        self.run("正在选择编辑器…", w, cx, || {
            qing_desktop::editor_process::pick_editor().map(Outcome::Editor)
        });
    }
    pub(super) fn save_editor(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        let path = self.editor.clone();
        let expected = self.original_editor.clone();
        self.run("正在保存外部编辑器…", w, cx, move || {
            if !model::editor_path(&path)
                || !path.is_empty() && !std::path::Path::new(&path).is_file()
            {
                return Err("请重新选择仍然可用的 EXE 程序。".into());
            }
            let current = settings.save_editor(&expected, &path)?;
            Ok(Outcome::EditorResult {
                saved: current == path,
                current,
            })
        });
    }
}
