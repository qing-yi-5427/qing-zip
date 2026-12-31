//! Stream metadata is only requested by an explicit command. Selection,
//! navigation and automatic refresh never enumerate streams or open payloads.
mod plan;
mod table;

use super::*;
use plan::Plan;

#[derive(Clone, Copy, Debug)]
pub(super) enum StreamCmd {
    SelectAll(bool),
    Toggle(usize),
    Focus(usize),
    Move(Move),
    Edit(usize),
    Done,
    CancelEdit,
    Refresh,
}

impl StreamCmd {
    // A list-row SetFocus is not an invocation. Pane selection, form
    // submission and the export command keep their own dispatch paths.
    pub(super) fn focus_request(input: accesskit::Action, command: Action) -> Option<Self> {
        match (input, command) {
            (accesskit::Action::Focus, Action::Form(FormCmd::Stream(Self::Toggle(i)))) => {
                Some(Self::Focus(i))
            }
            _ => None,
        }
    }
}

pub(super) struct StreamList {
    plan: Arc<Plan>,
    current: bool,
    cursor: usize,
    editing: Option<usize>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    drag: std::rc::Rc<std::cell::Cell<Option<f32>>>,
}

impl StreamList {
    fn store_edit(&mut self, field: &Entity<Field>, cx: &App) {
        if let Some(index) = self.editing.take() {
            Arc::make_mut(&mut self.plan).rename(index, field.read(cx).value().to_owned());
        }
    }

    pub(super) fn can_export(&self) -> bool {
        self.current && !self.plan.selected.is_empty()
    }

    pub(super) fn shortcut(&self, event: &KeyDownEvent, w: &Window) -> Option<StreamCmd> {
        if !self.current || !self.focus.is_focused(w) || self.plan.count() == 0 {
            return None;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if modifiers.alt {
            return None;
        }
        if let Some(motion) = keyboard::motion(key) {
            return Some(StreamCmd::Move(motion));
        }
        if event.is_held {
            return None;
        }
        match key {
            "a" if modifiers.control => Some(StreamCmd::SelectAll(!modifiers.shift)),
            "r" if modifiers.control => Some(StreamCmd::Refresh),
            "space" => Some(StreamCmd::Toggle(self.cursor)),
            "enter" | "f2" => Some(StreamCmd::Edit(self.cursor)),
            "escape" if self.editing.is_some() => Some(StreamCmd::CancelEdit),
            _ => None,
        }
    }
}

impl Files {
    pub(super) fn streams(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.panes[i].ready().ok().and_then(Place::single_local) else {
            return self.error("请选择一个普通本地文件或文件夹。", cx);
        };
        self.read_streams(entry.path.clone(), self.target_directory(i), w, cx);
    }

    fn read_streams(
        &mut self,
        path: String,
        folder: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = if let Some(Form {
            sheet: Sheet::Streams(list),
            fields,
            ..
        }) = &mut self.form
        {
            list.store_edit(&fields[1], cx);
            // A cancelled or failed refresh must not make stale rows exportable.
            list.current = false;
            Some(list.plan.clone())
        } else {
            None
        };
        let control = Control::default();
        let job = Running::metadata("正在读取数据流信息…", control.clone());
        let id = job.id;
        self.running = Some(job);
        w.focus(&self.focus);
        self.background(
            w,
            cx,
            move || {
                if control.cancelling() {
                    return Err("已停止读取。".to_owned());
                }
                let data = file_workspace::list_streams(&path)?;
                if data.revision.is_empty() || !workspace::same_directory(&path, &data.path) {
                    return Err("清单来源未确认，请重新读取。".to_owned());
                }
                if previous.is_some_and(|plan| plan.same_inventory(&data)) {
                    Ok(None)
                } else {
                    Ok(Some(Arc::new(Plan::new(data))))
                }
            },
            move |v, result, w, cx| {
                if Running::finish(&mut v.running, id).is_none() {
                    cx.background_executor()
                        .spawn(async move { drop(result) })
                        .detach();
                    return;
                }
                match result {
                    Ok(None) => {
                        if let Some(Form {
                            sheet: Sheet::Streams(list),
                            ..
                        }) = &mut v.form
                        {
                            list.current = true;
                            if list.plan.count() != 0 {
                                w.focus(&list.focus);
                            }
                        }
                    }
                    Ok(Some(plan)) => v.show_streams(plan, folder, w, cx),
                    Err(error) => v.error(error, cx),
                }
            },
        );
        cx.notify();
    }

    fn show_streams(
        &mut self,
        plan: Arc<Plan>,
        folder: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prior = match self.form.as_ref().map(|f| &f.sheet) {
            Some(Sheet::Streams(list)) => Some(list.plan.clone()),
            _ => None,
        };
        let focus = cx.focus_handle().tab_stop(true).tab_index(0);
        let nonempty = plan.count() != 0;
        let list = StreamList {
            plan,
            current: true,
            cursor: 0,
            editing: None,
            focus: focus.clone(),
            scroll: Default::default(),
            drag: Default::default(),
        };
        self.show(
            Sheet::Streams(list),
            vec![
                (folder, "导出文件夹", false),
                ("".into(), "输出文件名", false),
            ],
            w,
            cx,
        );
        if nonempty {
            w.focus(&focus);
        }
        if let Some(prior) = prior {
            if prior.has_customization() {
                self.error("清单已变化，之前的选择和输出文件名未沿用。请重新核对。", cx);
            }
            cx.background_executor()
                .spawn(async move { drop(prior) })
                .detach();
        }
    }

    pub(super) fn stream_command(
        &mut self,
        command: StreamCmd,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Form {
            sheet: Sheet::Streams(list),
            fields,
            error,
            ..
        }) = &mut self.form
        else {
            return;
        };
        if !list.current && !matches!(command, StreamCmd::Refresh) {
            return;
        }
        let count = list.plan.count();
        if let StreamCmd::Focus(i) = command {
            // Moving the cursor must preserve the selection, pending edit,
            // and any warning shown by the previous action.
            if i < count {
                list.cursor = i;
                reveal_row(&list.scroll, i, table::ROW_HEIGHT);
                w.focus(&list.focus);
            }
            return;
        }
        error.clear();
        match command {
            StreamCmd::SelectAll(selected) => {
                if let Err(message) = Arc::make_mut(&mut list.plan).select_all(selected) {
                    *error = message.into();
                }
                w.focus(&list.focus);
            }
            StreamCmd::Toggle(i) if i < count => {
                if let Err(message) = Arc::make_mut(&mut list.plan).toggle(i) {
                    *error = message.into();
                }
                list.cursor = i;
                w.focus(&list.focus);
            }
            StreamCmd::Move(motion) if count > 0 => {
                let rows = keyboard::page_rows(&list.scroll, table::ROW_HEIGHT);
                list.cursor = motion.target(list.cursor, count, 1, rows);
                list.scroll
                    .scroll_to_item(list.cursor, keyboard::scroll_for(motion));
            }
            StreamCmd::Edit(i) if i < count => {
                list.store_edit(&fields[1], cx);
                list.cursor = i;
                list.editing = Some(i);
                let name = list.plan.output_name(i).to_owned();
                let field = fields[1].clone();
                field.update(cx, |f, c| f.set(name, c));
                let generation = self.form_generation;
                cx.defer_in(w, move |v, w, cx| {
                    if generation == v.form_generation && !v.busy()
                        && matches!(&v.form, Some(Form { sheet: Sheet::Streams(current), .. }) if current.editing == Some(i))
                    {
                        field.update(cx, |f, c| f.focus(w, c, true));
                    }
                });
            }
            StreamCmd::Done => {
                list.store_edit(&fields[1], cx);
                w.focus(&list.focus);
            }
            StreamCmd::CancelEdit => {
                list.editing = None;
                w.focus(&list.focus);
            }
            StreamCmd::Refresh => {
                let path = list.plan.inventory.path.clone();
                let folder = fields[0].read(cx).value().to_owned();
                self.read_streams(path, folder, w, cx);
            }
            _ => {}
        }
    }

    pub(super) fn export(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Form {
            sheet: Sheet::Streams(list),
            fields,
            ..
        }) = &mut self.form
        else {
            return;
        };
        if list.editing.is_some() && fields[1].read(cx).focused(w) {
            return self.stream_command(StreamCmd::Done, w, cx);
        }
        if !list.can_export() {
            return;
        }
        list.store_edit(&fields[1], cx);
        let folder = fields[0].read(cx).value().to_owned();
        let plan = list.plan.clone();
        self.choosing = true;
        w.focus(&self.focus);
        self.background(
            w,
            cx,
            move || (plan.prepare(&folder), folder),
            move |v, (result, folder), w, cx| {
                v.choosing = false;
                match result {
                    Ok((request, names)) => v.start(
                        request,
                        Intent::Export { folder, names },
                        "导出附加数据流",
                        w,
                        cx,
                    ),
                    Err(error) => v.error(error, cx),
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, FormCmd, PaneCmd, StreamCmd};
    use accesskit::Action::{Click, Focus};

    #[test]
    fn stream_focus_is_separate_from_clicks_pane_actions_and_form_submission() {
        let row = Action::Form(FormCmd::Stream(StreamCmd::Toggle(3)));
        assert!(matches!(
            StreamCmd::focus_request(Focus, row),
            Some(StreamCmd::Focus(3))
        ));
        assert!(StreamCmd::focus_request(Click, row).is_none());
        for other in [
            Action::Pane(0, PaneCmd::Toggle(3)),
            Action::Pane(1, PaneCmd::Streams),
            Action::Form(FormCmd::Submit),
            Action::Form(FormCmd::Confirm),
            Action::Form(FormCmd::Focus(1)),
            Action::Form(FormCmd::Stream(StreamCmd::Edit(3))),
            Action::Form(FormCmd::Stream(StreamCmd::Refresh)),
            Action::Form(FormCmd::Stream(StreamCmd::SelectAll(true))),
        ] {
            assert!(StreamCmd::focus_request(Focus, other).is_none());
        }
    }
}
