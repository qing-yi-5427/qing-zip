use super::*;
use std::collections::HashSet;

impl BatchWindow {
    pub(super) fn new_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.edit = Some(Edit::New);
        self.mode = self.preferred_mode;
        self.policy = self.default_policy;
        self.deep_form.recycle = false;
        self.deep_form.remember_password = false;
        self.report = None;
        self.past_report = false;
        self.review = None;
        self.confirmation = None;
        self.reset_fields(w, cx);
        self.inputs_changed(cx);
    }

    pub(super) fn reset_fields(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.passwords.clear();
        self.details_scroll = ScrollArea::default();
        self.deep_form.tab = None;
        self.typing_path = false;
        self.path_entry.update(cx, |f, c| f.set("", c));
        self.secret.update(cx, |f, c| f.set("", c));
        self.secret_index = None;
        self.vault = None;
        self.outcomes = None;
        self.selected = 0;
        self.scroll = UniformListScrollHandle::new();
        self.generation = self.generation.wrapping_add(1);
        w.focus(&self.root);
    }

    pub(super) fn show_report(&mut self, report: Report, w: &mut Window, cx: &mut Context<Self>) {
        if !report.restored() && self.edit == Some(Edit::New) {
            self.inputs = Arc::new(Vec::new());
            self.preferred_mode = Mode::Test;
        }
        let report = Arc::new(report);
        if !report.is_saved() && report.summary.pending == 0 && report.active_deep().is_none() {
            cx.set_global(LatestBatch(report.clone()));
        }
        self.show_receipt(report, w, cx);
        self.past_report = false;
    }

    pub(super) fn previous(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.show_previous = false;
        if let Some(latest) = cx.try_global::<LatestBatch>() {
            let report = latest.0.clone();
            self.show_receipt(report, w, cx);
            self.past_report = true;
        } else {
            self.new_draft(w, cx);
        }
    }

    fn show_receipt(&mut self, report: Arc<Report>, w: &mut Window, cx: &mut Context<Self>) {
        self.reset_fields(w, cx);
        self.notice = report.warnings.join(" ");
        self.mode = report.mode;
        self.policy = report.policy;
        self.edit = None;
        self.confirmation = None;
        self.selected = report
            .entries
            .iter()
            .position(|e| e.deep.is_some())
            .or_else(|| {
                report
                    .entries
                    .iter()
                    .position(|e| e.status != Status::Complete || e.skipped > 0)
            })
            .unwrap_or(0);
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Center);
        self.deep_form.recycle = report.deep.as_ref().is_some_and(|r| r.recycle_pending);
        self.deep_form.remember_password = false;
        if report.deep.is_some() {
            self.selected = 0;
            self.scroll = UniformListScrollHandle::new();
        }
        self.report = Some(report);
    }

    pub(super) fn edit_report(&mut self, edit: Edit, w: &mut Window, cx: &mut Context<Self>) {
        let Some(report) = self.report.clone() else {
            return;
        };
        if report.active_deep().is_some() {
            return;
        }
        if edit == Edit::New {
            if !report.is_saved() && report.summary.pending == 0 {
                self.new_draft(w, cx)
            }
            return;
        }
        self.reset_fields(w, cx);
        self.edit = Some(edit);
        self.policy = match edit {
            Edit::Skipped => Policy::Rename,
            Edit::Failed if report.policy == Policy::Overwrite && report.summary.failed > 0 => {
                Policy::Error
            }
            _ => report.policy,
        };
        self.selected = (0..report.entries.len())
            .find(|i| self.targeted(*i))
            .unwrap_or(0);
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Center);
    }

    pub(super) fn targeted(&self, i: usize) -> bool {
        match self.edit {
            Some(Edit::New) => i < self.inputs.len(),
            Some(edit) => self
                .report
                .as_ref()
                .and_then(|r| r.entries.get(i))
                .is_some_and(|e| match edit {
                    Edit::Resume => e.status == Status::Pending,
                    Edit::Failed => e.status == Status::Failed,
                    Edit::Skipped => !e.skipped_members().is_empty(),
                    Edit::New => false,
                }),
            None => false,
        }
    }

    pub(super) fn drafting(&self) -> bool {
        self.edit == Some(Edit::New)
            && !self.typing_path
            && self.deep_form.tab.is_none()
            && self.review.is_none()
            && self.secret_index.is_none()
            && self.vault.is_none()
            && self.confirmation.is_none()
            && self.task.is_none()
    }

    pub(super) fn inputs_changed(&mut self, cx: &mut Context<Self>) {
        if self.mode == Mode::Deep {
            self.secret.update(cx, |f, c| f.set("", c));
            self.deep_form.remember_password = false;
            self.deep_form.recycle = false;
        }
        let current = self.destination.read(cx).value();
        let follow = current.is_empty() || current == self.suggested;
        self.suggested = common_folder(&self.inputs).unwrap_or_default();
        if follow {
            self.destination
                .update(cx, |f, c| f.set(self.suggested.clone(), c));
        }
        self.selected = self.selected.min(self.inputs.len().saturating_sub(1));
        self.generation = self.generation.wrapping_add(1);
        cx.notify();
    }

    pub(super) fn add(&mut self, items: Vec<String>, cx: &mut Context<Self>) {
        if !self.drafting() || items.is_empty() {
            return;
        }
        let inputs = Arc::make_mut(&mut self.inputs);
        let mut seen: HashSet<&str> = inputs.iter().map(String::as_str).collect();
        let added = items
            .iter()
            .filter(|s| !s.trim().is_empty() && seen.insert(s.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        drop(seen);
        if added.is_empty() {
            self.notice = "这些路径已在列表中。".into();
            return;
        }
        self.selected = inputs.len();
        inputs.extend(added);
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Center);
        self.notice.clear();
        self.inputs_changed(cx);
    }

    pub(super) fn remove(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.inputs.len() {
            return;
        }
        Arc::make_mut(&mut self.inputs).remove(index);
        self.passwords = std::mem::take(&mut self.passwords)
            .into_iter()
            .filter(|(i, _)| *i != index)
            .map(|(i, key)| (if i > index { i - 1 } else { i }, key))
            .collect();
        self.inputs_changed(cx);
    }

    pub(super) fn paste(&mut self, w: &Window, cx: &mut Context<Self>) {
        let read_files = clipboard::file_reader(self.hwnd, cx);
        let text = clipboard::read_text(cx);
        self.launch(Task::Dialog, w, cx, move |_, _| {
            let mut paths = read_files()?;
            if paths.is_empty() {
                paths = text
                    .unwrap_or_default()
                    .lines()
                    .map(|s| s.trim().trim_matches('"'))
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            if paths.is_empty() {
                return Err("请先复制文件或每行一条的文件路径。".into());
            }
            Ok(Outcome::Inputs(paths))
        });
    }
}
