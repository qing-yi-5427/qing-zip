use super::*;

impl BatchWindow {
    fn entry(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t;
        let selected = self
            .vault
            .as_ref()
            .map_or(self.selected == i, |v| v.selected() == Some(i));
        let mut item = row()
            .id(("batch-entry", i))
            .relative()
            .w_full()
            .h(px(59.))
            .px(px(18.))
            .gap(px(11.))
            .cursor_pointer()
            .when(selected, |s| s.bg(t.tint))
            .when(!selected, |s| s.hover(move |h| h.bg(t.surface)));
        let (action, description) = if let Some(vault) = &self.vault {
            let Some(name) = vault.label(i) else {
                return div().into_any_element();
            };
            item = item
                .child(icon("key", 18., t.accent))
                .child(label(name.to_owned(), t.ink).flex_auto())
                .child(space())
                .child(icon("right", 14., t.muted));
            (Action::Use(i), name.to_owned())
        } else if let Some(group) = self.group() {
            let Some(line) = group.line(i) else {
                return div().into_any_element();
            };
            let path = caption(line.path);
            item = item
                .child(file_icon(line.path, line.folder, 24., t, cx))
                .child(
                    col()
                        .flex_auto()
                        .gap(px(2.))
                        .child(label(caption(leaf(line.path)), t.ink).w_full())
                        .child(sub(caption(line.description), t).w_full()),
                )
                .child(
                    label(
                        line.tag,
                        if line.pending {
                            t.gold
                        } else if line.folder {
                            t.green
                        } else {
                            t.secondary
                        },
                    )
                    .flex_none(),
                );
            (
                Action::Select(i),
                format!("{}  {path}\n{}", line.tag, caption(line.description)),
            )
        } else if let Some(review) = self.review.as_ref().filter(|_| self.mode == Mode::Deep) {
            let Some(entry) = review.entries().get(i) else {
                return div().into_any_element();
            };
            item = item.child(file_icon(&entry.path, false, 24., t, cx)).child(
                col()
                    .flex_auto()
                    .gap(px(2.))
                    .child(label(caption(leaf(&entry.path)), t.ink).w_full())
                    .child(sub(caption(&entry.path), t).w_full()),
            );
            (
                Action::Review(i),
                format!("{} → {}", caption(&entry.path), caption(&entry.dest)),
            )
        } else if let Some(review) = &self.review {
            let Some(conflict) = review.conflicts().get(i) else {
                return div().into_any_element();
            };
            let source = format!(
                "{} · {}",
                caption(leaf(&conflict.source)),
                caption(&conflict.member)
            );
            let target = caption(&conflict.target);
            item = item.child(icon("file", 21., t.red)).child(
                col()
                    .flex_auto()
                    .gap(px(2.))
                    .child(label(source, t.ink).w_full())
                    .child(sub(target.clone(), t).w_full()),
            );
            if let (Some(old), Some(new)) = (conflict.existing_size, conflict.archive_size) {
                item = item.child(sub(format!("{} → {}", bytes(old), bytes(new)), t).flex_none());
            }
            (
                Action::Review(i),
                format!("{} → {target}", caption(&conflict.source)),
            )
        } else {
            let Some(path) = self.entry_path(i) else {
                return div().into_any_element();
            };
            let (rendered, description) = self.source_row(i, path, item, cx);
            item = rendered;
            (Action::Select(i), description)
        };
        let hint = description.clone();
        item.child(self.ax.target_as(
            description,
            action,
            selected,
            accesskit::Role::ListBoxOption,
        ))
        .tooltip(move |_, cx| cx.new(|_| Hint(hint.clone().into(), t)).into())
        .on_click(cx.listener(move |v, _, w, cx| v.act(action, w, cx)))
        .into_any_element()
    }

    fn source_row(
        &self,
        i: usize,
        path: &str,
        mut item: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, String) {
        let t = self.t;
        let entry = self
            .progress
            .outcomes
            .get(&i)
            .or_else(|| self.report.as_ref()?.entries.get(i));
        let pending = self.targeted(i) && !self.progress.outcomes.contains_key(&i);
        let dest = if let Some(e) = entry {
            e.output.as_ref().unwrap_or(&e.dest).clone()
        } else {
            projected_destination(self.destination.read(cx).value(), path, i, self.mode)
        };
        let source_parent = parent(path);
        let base = self.report.as_ref().map_or_else(
            || self.destination.read(cx).value(),
            |r| r.destination.as_str(),
        );
        let subtitle = if let Some(e) = entry.filter(|e| !pending && !e.message.is_empty()) {
            caption(&e.message)
        } else if self.mode == Mode::Deep {
            let target = if dest.is_empty() {
                &source_parent
            } else {
                &dest
            };
            if let Ok(stem) = qzip_core::archive_stem(path) {
                // Keep the changing folder name visible at minimum width. The
                // destination field already displays the shared parent and
                // the tooltip retains the full source and destination.
                if target == base && !self.suggested.is_empty() {
                    format!("预计  →  {}", caption(&stem))
                } else {
                    format!("{}  →  {}", caption(leaf(&source_parent)), caption(&stem))
                }
            } else {
                caption(&source_parent)
            }
        } else if self.mode == Mode::Extract && !dest.is_empty() {
            let output = if parent(&dest) == base {
                leaf(&dest)
            } else {
                &dest
            };
            if !self.suggested.is_empty() {
                format!("→ {}", caption(output))
            } else {
                format!("{}  →  {}", caption(leaf(&source_parent)), caption(output))
            }
        } else {
            caption(&source_parent)
        };
        item = item
            .child(
                sub((i + 1).to_string(), t)
                    .w(px(27.))
                    .text_right()
                    .flex_none(),
            )
            .child(file_icon(path, false, 24., t, cx))
            .child(
                col()
                    .flex_auto()
                    .gap(px(2.))
                    .child(
                        label(caption(leaf(path)), t.ink)
                            .w_full()
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(sub(subtitle.clone(), t).w_full()),
            );
        let mut status = "";
        if self.progress.current == Some(i) {
            status = "进行中";
            item = item.child(label(status, t.accent));
        } else if pending
            && !self.typing_path
            && self.secret_index.is_none()
            && self.task.is_none()
            && self.confirmation.is_none()
        {
            if self.mode != Mode::Deep {
                let set = self.passwords.contains_key(&i);
                item = item.child(self.button(
                    cx,
                    Action::Secret(i),
                    "key",
                    "",
                    if set { Kind::Active } else { Kind::Plain },
                ));
            }
            if self.edit == Some(Edit::New) {
                item = item.child(self.button(cx, Action::Remove(i), "close", "", Kind::Plain));
            } else {
                status = "待处理";
                item = item.child(label(status, t.accent));
            }
        } else if let Some(e) = entry.filter(|_| !pending) {
            status = e.label();
            let color = match e.status {
                Status::Complete if e.skipped == 0 => t.green,
                Status::Failed if !e.awaiting_review => t.red,
                Status::Pending => t.muted,
                _ => t.gold,
            };
            let symbol = if e.status == Status::Complete && e.skipped == 0 {
                "check"
            } else {
                "info"
            };
            item = item.child(
                row()
                    .gap(px(5.))
                    .flex_none()
                    .child(icon(symbol, 15., color))
                    .child(label(status, color)),
            );
        }
        (
            item,
            format!(
                "{}  {status}\n{subtitle}\n{}",
                caption(path),
                caption(&dest)
            ),
        )
    }

    pub(super) fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t;
        let n = self.len();
        if n == 0 {
            return col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(icon("archive", 40., t.accent))
                .child(
                    label("将压缩包拖到这里", t.ink)
                        .mt(px(5.))
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(sub("Ctrl+O 添加文件，Ctrl+V 粘贴多行路径", t))
                .into_any_element();
        }
        let list = uniform_list(
            ("batch-list", self.generation),
            n,
            cx.processor(|v, range: std::ops::Range<usize>, _, cx| {
                range.map(|i| v.entry(i, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.scroll.clone())
        .flex_1()
        .min_h_0()
        .w_full();
        self.list_scroll
            .list("batch-viewport", list, self.scroll.clone(), t, cx)
            .flex_1()
            .into_any_element()
    }
}
