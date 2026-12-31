//! Shared source list for creation, adding to an archive and file digests.
use super::*;
use qing_zip::compression::names;
mod layout;
mod list;
mod locations;
pub(super) mod selection;
use selection::Additions;

const ROW_HEIGHT: f32 = 36.;

#[derive(Default)]
pub(super) struct Sources {
    list: list::List,
    names: names::Projection,
    locations: locations::Locations,
}

impl Form {
    pub(super) fn source_list(&self) -> bool {
        self.lines
            .iter()
            .any(|line| matches!(line.part, Part::Sources))
    }

    pub(super) fn project_names(&mut self) {
        self.intake.names = if self.checked("separate") {
            names::Projection::default()
        } else {
            names::Projection::new(&self.sources, &self.aliases)
        };
        self.intake.locations = locations::Locations::new(&self.sources, &self.intake.names);
    }

    fn can_alias(&self) -> bool {
        matches!(self.kind, FormType::Create)
            && !self.checked("separate")
            && names::supported(self.get("format"))
    }

    fn update_aliases(&mut self, reset: bool) -> Result<(), String> {
        if !matches!(self.kind, FormType::Create) {
            return Err("当前窗口不支持修改包内名称。".into());
        }
        if reset {
            self.aliases.fill(String::new());
        } else {
            if !self.can_alias() {
                return Err("此格式不支持修改包内名称。".into());
            }
            let updates = self
                .intake
                .names
                .indices()
                .map(|i| names::with_parent(&self.sources[i]).map(|name| (i, name)))
                .collect::<Option<Vec<_>>>()
                .ok_or("部分来源没有可保留的上级目录，请单独修改包内名称。")?;
            for (i, name) in updates {
                self.aliases[i] = name;
            }
        }
        self.edited();
        self.project_names();
        if let Some(i) = self.intake.names.indices().next() {
            navigation::reveal_row(&self.sources_scroll, i, ROW_HEIGHT);
            if !reset {
                self.error = "保留上一级后仍有冲突。请修改包内名称或分别压缩。".into();
            }
        }
        Ok(())
    }
}

impl Work {
    // Only raw drop targets need this check. Shell deliveries and the
    // ordinary intake service already resolved their Windows spellings.
    pub(super) fn dropped_sources(
        &mut self,
        files: Vec<String>,
        add_to_archive: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (initial, pending) = match selection::prepare(&[], files) {
            Additions::Ready(items) => (items, None),
            Additions::Review(review) => (vec![], Some(review)),
        };
        if add_to_archive {
            self.add_sheet(initial, w, cx)?;
        } else {
            self.show_create(initial, w, cx);
        }
        if let Some(review) = pending {
            self.review_sources(review, w, cx);
        }
        Ok(())
    }

    pub(crate) fn add_sources(
        &mut self,
        files: Vec<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = self.form.as_ref().filter(|f| f.source_list() && !f.busy) else {
            return;
        };
        match selection::prepare(&f.sources, files) {
            Additions::Ready(items) => self.append_sources(items, w, cx),
            Additions::Review(review) => self.review_sources(review, w, cx),
        }
    }

    fn review_sources(
        &mut self,
        review: selection::Review,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = self.form.as_mut().filter(|f| f.source_list() && !f.busy) else {
            return;
        };
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if let Some(old) = f.cancel_task.replace(stop.clone()) {
            old.store(true, Ordering::Release);
        }
        self.dialog_task(
            w,
            cx,
            move || {
                review.resolve(|path| {
                    if stop.load(Ordering::Acquire) {
                        return Err("已取消来源核对。".into());
                    }
                    instance::canonical_compression_path(path)
                        .map_err(|e| format!("未添加本次选择。{e}"))
                })
            },
            |v, additions, w, cx| {
                if let Some(f) = v.form.as_mut() {
                    f.cancel_task = None;
                }
                v.append_sources(additions, w, cx);
            },
        );
    }

    pub(super) fn append_sources(
        &mut self,
        files: Vec<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = self.form.as_mut().filter(|f| f.source_list() && !f.busy) else {
            return;
        };
        if files.is_empty() {
            self.announce_form("这些来源已在清单中。", cx);
            return;
        }
        let original = f.sources.len();
        f.sources.extend(files);
        f.aliases.resize(f.sources.len(), String::new());
        f.intake.list.appended();
        if f.intake.list.cursor.is_none() {
            navigation::reveal_row(&f.sources_scroll, original, ROW_HEIGHT);
        }
        f.edited();
        self.field_changed("sources", w, cx);
        cx.notify();
    }

    pub(super) fn edit_sources(
        &mut self,
        key: Key,
        one: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self
            .form
            .as_mut()
            .filter(|f| f.source_list())
            .ok_or("来源清单已关闭。")?;
        let list = &mut f.intake.list;
        let count = f.sources.len();
        match key {
            "reset-names" | "keep-parent" => return f.update_aliases(key == "reset-names"),
            "clear-sources" => list.all(count),
            "undo-remove" => {
                if list.restore(&mut f.sources, &mut f.aliases).is_none() {
                    return Ok(());
                }
            }
            "unselect-sources" => {
                list.clear();
                return Ok(());
            }
            "remove-selected" => {}
            _ => return Ok(()),
        }
        if key != "undo-remove" && list.remove(&mut f.sources, &mut f.aliases, one).is_none() {
            return Ok(());
        }
        if let Some(index) = list.cursor {
            navigation::reveal_row(&f.sources_scroll, index, ROW_HEIGHT);
        }
        f.source_icons.reset();
        f.edited();
        w.focus(&self.root);
        self.field_changed("sources", w, cx);
        cx.notify();
        Ok(())
    }

    pub(crate) fn remove_source(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.edit_sources("remove-selected", Some(i), w, cx);
    }

    pub(crate) fn select_source(
        &mut self,
        id: u64,
        index: usize,
        m: Modifiers,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.writing() || self.closing || self.popup.is_some() {
            return;
        }
        if let Some(f) = self
            .form
            .as_mut()
            .filter(|f| f.id == id && f.source_list() && index < f.sources.len())
        {
            f.intake.list.choose(index, m.control, m.shift);
            w.focus(&self.root);
            cx.notify();
        }
    }

    pub(crate) fn sources_key(
        &mut self,
        key: &str,
        m: Modifiers,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(f) = self.form.as_mut().filter(|f| f.source_list() && !m.alt) else {
            return false;
        };
        let count = f.sources.len();
        let can_alias = f.can_alias();
        let list = &mut f.intake.list;
        match key {
            "z" if m.control && !m.shift && list.can_undo() => {
                self.act(Action::Dialog("undo-remove"), w, cx)
            }
            "a" if m.control && !m.shift && count > 0 => {
                list.all(count);
                w.focus(&self.root);
                cx.notify();
            }
            "delete" if !m.modified() && !list.selected.is_empty() => {
                self.act(Action::Dialog("remove-selected"), w, cx)
            }
            "escape" if !m.modified() && !list.selected.is_empty() => {
                self.act(Action::Dialog("unselect-sources"), w, cx)
            }
            "f2" if !m.modified() && can_alias && list.selected.len() == 1 => {
                let index = *list.selected.iter().next().unwrap();
                self.act(Action::Alias(index), w, cx);
            }
            _ if count > 0 => {
                let last = count - 1;
                let current = list.cursor.unwrap_or(0);
                let page = || navigation::page(&f.sources_scroll, ROW_HEIGHT);
                let target = match key {
                    "home" => 0,
                    "end" => last,
                    "up" => current.saturating_sub(1),
                    "down" => list.cursor.map_or(0, |i| (i + 1).min(last)),
                    "pageup" => current.saturating_sub(page()),
                    "pagedown" => (current + page()).min(last),
                    "space" if list.cursor.is_some() => current,
                    _ => return false,
                };
                if m.control && !m.shift && key != "space" {
                    list.cursor = Some(target);
                } else {
                    list.choose(target, m.control || key == "space", m.shift);
                }
                navigation::reveal_row(&f.sources_scroll, target, ROW_HEIGHT);
                w.focus(&self.root);
                cx.notify();
            }
            _ => return false,
        }
        true
    }
}
