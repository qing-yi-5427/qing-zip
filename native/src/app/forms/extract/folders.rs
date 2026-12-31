//! Browse only on explicit request. Changing levels replaces the chooser
//! and preserves the extraction sheet underneath, including its credentials.
use super::*;
use accesskit::Role;
use std::sync::atomic::AtomicBool;

const CURRENT: &str = "使用当前目录";
const CHOSEN: &str = "使用所选目录";
const EXPIRED: &str = "原来的解压范围已变化，请重新打开解压面板。";

struct Folders {
    base: String,
    rows: Vec<(String, String)>,
}

impl Folders {
    fn read(path: String, stop: &AtomicBool) -> Result<Self, String> {
        let (base, entries) = desktop::desktop::subfolders(&path, stop)?;
        Ok(Self {
            base,
            rows: entries
                .into_iter()
                .map(|entry| (entry.name, entry.path))
                .collect(),
        })
    }
}

impl Form {
    fn folder_choice(&self, base: &str) -> Result<String, String> {
        match self.selected {
            None => Ok(base.to_owned()),
            Some(i) => self
                .rows
                .get(i)
                .map(|row| row.1.clone())
                .ok_or_else(|| "文件夹列表已更新，请重新选择。".into()),
        }
    }

    pub(in crate::app::forms) fn cancel_folder_read(&mut self) {
        if matches!(self.kind, FormType::Folders(_) | FormType::Extract)
            && let Some(stop) = self.cancel_task.take()
        {
            stop.store(true, Ordering::Release);
        }
    }

    pub(in crate::app::forms) fn selected_folder(&mut self) {
        if matches!(self.kind, FormType::Folders(_)) {
            self.submit = CHOSEN.into();
        }
    }

    pub(in crate::app::forms) fn folder_shortcut(&self, action: &Action) -> Option<Key> {
        let FormType::Folders(base) = &self.kind else {
            return None;
        };
        match action {
            Action::Dialog("folder-enter") if self.selected.is_none() => Some("folder-enter"),
            Action::Dialog("folder-up") if Path::new(base).parent().is_none() => Some("folder-up"),
            _ => None,
        }
    }
}

impl Work {
    fn current_destination(&self) -> bool {
        self.form
            .as_ref()
            .and_then(|f| match f.kind {
                FormType::Extract => Some(f),
                FormType::Folders(_) => f.parent.as_deref(),
                _ => None,
            })
            .and_then(|f| f.location.as_ref())
            .is_some_and(|p| Some(p.source) == self.active_listing())
    }

    pub(in crate::app::forms) fn browse_folders(
        &mut self,
        action: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.current_destination() {
            return Err(EXPIRED.into());
        }
        let f = self.form.as_mut().ok_or(EXPIRED)?;
        if f.busy {
            return Ok(());
        }
        let path = match (&f.kind, action) {
            (FormType::Extract, "subfolders") => f.destination(cx)?,
            (FormType::Folders(base), "folder-refresh") => base.clone(),
            (FormType::Folders(base), "folder-up") => {
                let parent = parent(base);
                if parent.is_empty() {
                    return Ok(());
                }
                parent
            }
            (FormType::Folders(base), "folder-enter") if f.selected.is_some() => {
                f.folder_choice(base)?
            }
            _ => return Ok(()),
        };
        // Cancel a superseded read. The form generation also rejects late
        // delivery after a field edit, a selection change or dismissal.
        f.cancel_folder_read();
        let stop = Arc::new(AtomicBool::new(false));
        f.cancel_task = Some(stop.clone());
        self.dialog_task(
            w,
            cx,
            move || Folders::read(path, &stop),
            |v, listing, w, cx| {
                if !v.current_destination() {
                    v.error(EXPIRED, cx);
                    return;
                }
                let mut page = v.form(
                    FormType::Folders(listing.base.clone()),
                    "选择目标文件夹",
                    CURRENT,
                );
                page.width = 580.;
                page.pair("当前位置", caption(&listing.base));
                page.shortcuts([
                    (Action::Dialog("folder-up"), "上一级", "parent"),
                    (Action::Dialog("folder-enter"), "进入所选目录", "open"),
                    (Action::Dialog("folder-refresh"), "刷新", "refresh"),
                ]);
                if listing.rows.is_empty() {
                    page.note("当前目录没有子文件夹。");
                } else {
                    page.table(listing.rows);
                }
                if let Some(current) = &mut v.form {
                    current.cancel_task = None;
                    if matches!(current.kind, FormType::Folders(_)) {
                        v.form = current.parent.take().map(|f| *f);
                    }
                }
                v.show(page, w, cx);
            },
        );
        Ok(())
    }

    pub(in crate::app::forms) fn accept_folder(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or(EXPIRED)?;
        let FormType::Folders(base) = &f.kind else {
            return Err(EXPIRED.into());
        };
        if !self.current_destination() {
            return Err(EXPIRED.into());
        }
        let chosen = f.folder_choice(base)?;
        // No files are created or verified by selecting a location. The engine
        // rebuilds and checks its output plan when the user submits extraction.
        self.dismiss(w, cx);
        self.form.as_mut().ok_or(EXPIRED)?.set("dest", chosen, cx);
        self.extraction_changed("dest", w, cx);
        self.field_focus("dest", w, cx);
        Ok(())
    }

    pub(in crate::app) fn folder_key(&self, key: &str) -> Option<Action> {
        if !matches!(self.form.as_ref()?.kind, FormType::Folders(_)) {
            return None;
        }
        match key {
            "right" => Some(Action::Dialog("folder-enter")),
            "left" | "backspace" => Some(Action::Dialog("folder-up")),
            "f5" => Some(Action::Dialog("folder-refresh")),
            _ => None,
        }
    }

    pub(in crate::app::forms) fn folder_row(
        &self,
        f: &Form,
        i: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.t;
        let id = f.id;
        let line = row()
            .id(("dest-folder", i))
            .w_full()
            .relative()
            .h(px(f.table_row_height()))
            .px(px(9.))
            .gap(px(9.))
            .rounded(px(6.));
        let Some((name, _)) = f.rows.get(i) else {
            return line;
        };
        let selected = f.selected == Some(i);
        let name = caption(name);
        line.cursor_pointer()
            .when(selected, |e| e.bg(t.tint))
            .when(!selected, |e| e.hover(move |e| e.bg(t.surface)))
            .child(file_icon(&name, true, 20., t, cx))
            .child(fixed_text(name.clone(), if selected { t.accent } else { t.ink }).flex_1())
            .child(icon(
                "right",
                14.,
                if selected { t.accent } else { t.muted },
            ))
            .child(self.ax.target_in(
                id,
                format!("文件夹  {name}"),
                Action::Inspect(i),
                selected,
                Role::ListBoxOption,
            ))
            .on_click(pointer_click(cx, move |v, e, w, cx| {
                let Some(page) = v.form.as_ref().filter(|f| f.id == id) else {
                    return;
                };
                let again = selected && page.selected == Some(i) && e.click_count() == 2;
                let action = if again {
                    Action::Dialog("folder-enter")
                } else {
                    Action::Inspect(i)
                };
                v.act(action, w, cx);
            }))
    }
}
