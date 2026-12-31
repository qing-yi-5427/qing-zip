use super::*;
use accesskit::Role;
mod destination;
mod selected;

fn sheet_padding(width: f32) -> f32 {
    if width < 500. { 16. } else { 24. }
}

fn row_width(width: f32) -> Pixels {
    px(width - 2. * sheet_padding(width) - 28.)
}

impl Work {
    pub(crate) fn draw_form(&self, f: &Form, w: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        self.ax.scope(f.id);
        let t = self.t;
        let flat = self.shell;
        let top = self.titlebar_height();
        let cap = self.height - top - if flat { 0. } else { 24. };
        let width = (if flat {
            self.width
        } else {
            f.width.min(self.width - 42.)
        })
        .max(330.);
        let pad = sheet_padding(width);
        let body = col()
            .id(("body", f.id))
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(pad))
            .pt(px(4.))
            .pb(px(12.))
            .gap(px(10.));
        let body = self
            .ax
            .form_body(&f.scroll.handle, w.focused(cx), w.viewport_size(), || {
                f.lines
                    .iter()
                    .filter(|line| f.visible(line))
                    .fold(body, |body, line| {
                        body.child(self.part(f, &line.part, width, w, cx))
                    })
            });
        // Keep later Explorer selections visible while a password or
        // conflict is waiting. Do not replace the sheet or its input focus.
        let queued = (flat && self.deliveries.is_some() && !self.shell_queue.is_empty())
            .then(|| format!("等待 {} 项", self.shell_queue.len()));
        let reserve = if queued.is_some() { 132. } else { 40. };
        let heading = row()
            .w_full()
            .flex_none()
            .gap(px(12.))
            .pl(px(pad))
            .pr(px(pad - 6.))
            .py(px(15.))
            .child(
                title(
                    file_label::heading(&f.title, px(width - 2. * pad - reserve), 17., w),
                    t,
                )
                .text_size(px(17.))
                .flex_1()
                .relative()
                .child(self.ax.text(f.title.clone(), Role::Heading)),
            )
            .when_some(queued, |heading, text| {
                heading.child(
                    sub(text.clone(), t)
                        .flex_none()
                        .relative()
                        .child(self.ax.text(text, Role::Status)),
                )
            })
            .child(self.plain(cx, Action::Dismiss, "close", "").size(px(27.)));
        let mut footer = row()
            .w_full()
            .flex_none()
            .px(px(pad))
            .py(px(14.))
            .gap(px(8.))
            .border_t_1()
            .border_color(t.line);
        if f.preview_state.hidden() {
            let note = "正在核对压缩包…";
            footer = footer.child(
                sub(note, t)
                    .relative()
                    .child(self.ax.text(note.to_owned(), Role::Status)),
            );
        } else if f.copying.is_some() {
            let status = "正在核对文件…";
            footer = footer
                .child(
                    sub(status, t)
                        .relative()
                        .child(self.ax.text(status.to_owned(), Role::Status)),
                )
                .child(self.plain(cx, Action::Dialog("stop-copying"), "", "停止复制"));
        } else if f.busy {
            footer = footer.child(sub("处理中…", t));
        } else if flat && matches!(f.kind, FormType::Create | FormType::IncompleteGroup) {
            let waiting = self.waiting_compressions();
            if waiting > 0 {
                let text = format!("等待确认 {waiting} 份");
                footer = footer.child(
                    sub(text.clone(), t)
                        .relative()
                        .child(self.ax.text(text, Role::Status)),
                );
            }
            if (width >= 472. || waiting == 0)
                && self
                    .jobs
                    .iter()
                    .any(|job| job.operation == "create" && !job.running())
            {
                footer =
                    footer.child(self.plain(cx, Action::CompressionReceipts, "info", "最近结果"));
            }
        } else if let Some(pane) = f.text_pane() {
            footer = footer.child(self.plain(
                cx,
                Action::Dialog("copy-preview"),
                "copy",
                pane.copy_label(),
            ));
        }
        footer = footer.child(space()).child(
            self.button(cx, Action::Dismiss, "", f.cancel.clone(), Kind::Subtle)
                .min_w(px(76.)),
        );
        if !f.submit.is_empty() && !f.preview_state.hidden() {
            // The options can scroll out of sight. Keep the effect on the
            // original visible in the fixed footer and its accessible name.
            let recycle = f.recycle_action();
            let label: SharedString =
                recycle.map_or_else(|| f.submit.clone().into(), SharedString::from);
            let kind = if f.destructive || recycle.is_some() {
                Kind::ConfirmDelete
            } else {
                Kind::Primary
            };
            let submit = if f.unreviewed_codepage() || f.invalid_destination(self.active_listing())
            {
                control_enabled(t, ("inactive-submit", f.id), "", label.clone(), kind, false)
                    .child(self.ax.disabled_button(label.to_string()))
            } else {
                self.button(cx, Action::Submit, "", label, kind)
                    .when(f.busy, |e| e.opacity(0.5))
            };
            footer = footer.child(submit.min_w(px(84.)));
        }
        let sheet = col()
            .id(("sheet", f.id))
            .tab_group()
            .relative()
            .w(px(width))
            .max_h(px(cap))
            .bg(t.bg)
            .when(flat, |e| e.h_full())
            .when(!flat, |e| e.rounded(px(13.)))
            .when(!flat && !t.high_contrast, |e| e.shadow_lg())
            .when(!flat && t.high_contrast, |e| {
                e.border_2().border_color(t.ink)
            })
            .overflow_hidden()
            .occlude()
            .when(
                f.intake_review() || (matches!(f.kind, FormType::Intake) && f.busy),
                |sheet| DropZone::Intake(f.id).bind(sheet, t.tint, cx),
            )
            .child(heading)
            .child(
                f.scroll
                    .wrap(("sheet-body", f.id), body.when(flat, |e| e.flex_1()), t, cx)
                    .when(flat, |e| e.flex_1()),
            )
            .when(!f.error.is_empty() && f.invalid_input().is_none(), |e| {
                e.child(
                    div()
                        .id("sheet-error")
                        .overflow_y_scroll()
                        .max_h(px(88.))
                        .w_full()
                        .px(px(pad))
                        .pb(px(12.))
                        .text_color(t.red)
                        .child(f.error.clone())
                        .relative()
                        .child(self.ax.text(f.error.clone(), Role::Alert)),
                )
            })
            .child(footer)
            .when(f.writing, |sheet| {
                self.ax.scope(u64::MAX - 2);
                sheet.child(div().absolute().inset_0().occlude().bg(t.bg.opacity(0.32)))
            });
        col()
            .id("overlay")
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .top(px(top))
            .occlude()
            .items_center()
            .justify_center()
            .when(!flat, |e| {
                e.bg(
                    Hsla::from(rgba(if t.dark { 0x00000075 } else { 0x10213d47 }))
                        .opacity(self.motion.scrim()),
                )
            })
            .child(sheet)
    }

    fn part(
        &self,
        f: &Form,
        part: &Part,
        width: f32,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.t;
        let caption_width = if width < 470. { 84. } else { 117. };
        let field_label = |text: &str| {
            label(text.to_owned(), t.secondary)
                .w(px(caption_width))
                .flex_none()
        };
        let line = || row().relative().w_full().flex_none().gap(px(8.));
        // Keep the previous geometry, but submit neither controls nor
        // accessibility targets for a preview whose owner is being verified.
        if f.preview_state.hidden() {
            let height = match part {
                Part::Buttons(_) => Some(30.),
                Part::Button(..) => Some(32.),
                Part::Input(..) | Part::Choice(..) => Some(33.),
                Part::Check(..) => Some(24.),
                _ => None,
            };
            if let Some(height) = height {
                return line().h(px(height)).into_any_element();
            }
        }
        match part {
            Part::Inline(controls, minimum) => {
                let stacked = width < *minimum;
                let mut group = if stacked {
                    col().gap(px(10.))
                } else {
                    row().gap(px(17.))
                }
                .w_full()
                .flex_none();
                for (index, child) in controls.iter().filter(|item| f.visible(item)).enumerate() {
                    let effective = if stacked || index == 0 {
                        width
                    } else {
                        width.min(456.)
                    };
                    let inner = self.part(f, &child.part, effective, w, cx);
                    group = group.child(
                        col()
                            .when(stacked, |e| e.w_full().flex_none())
                            .when(!stacked, |e| e.flex_1())
                            .child(inner),
                    );
                }
                group.into_any_element()
            }
            Part::Section(text) => row()
                .relative()
                .child(self.ax.text(text.clone(), Role::Heading))
                .w_full()
                .flex_none()
                .mt(px(6.))
                .gap(px(12.))
                .child(
                    label(text.clone(), t.secondary)
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex_none(),
                )
                .child(divider(t).flex_1())
                .into_any_element(),
            Part::Activity(id) => self.live_activity(*id).into_any_element(),
            Part::Outcome(status, headline) => {
                let (symbol, color) = activity::status(status, t);
                line()
                    .child(self.ax.text(format!("状态  {headline}"), Role::Status))
                    .child(field_label("状态"))
                    .child(icon(symbol, 16., color))
                    .child(label(headline.clone(), color).font_weight(FontWeight::MEDIUM))
                    .into_any_element()
            }
            Part::Formats(name, items) => {
                let mut formats = row()
                    .flex_1()
                    .min_w_0()
                    .flex_wrap()
                    .gap_x(px(13.))
                    .gap_y(px(3.));
                for item in items {
                    formats = formats.child(div().flex_none().max_w_full().child(item.clone()));
                }
                line()
                    .items_start()
                    .child(
                        self.ax
                            .text(format!("{name}  {}", items.join("、")), Role::Label),
                    )
                    .child(field_label(name))
                    .child(formats)
                    .into_any_element()
            }
            Part::Text(text) | Part::Preformatted(text) => div()
                .relative()
                .child(self.ax.text(text.clone(), Role::Label))
                .flex_none()
                .w_full()
                .when(matches!(part, Part::Preformatted(_)), |e| {
                    e.font_family("Consolas")
                        .text_size(px(12.))
                        .line_height(px(18.))
                })
                .child(text.clone())
                .into_any_element(),
            Part::PreviewMetadata(text) => {
                // The virtual text viewport reserves a single metadata row.
                // Keep the complete member location available on demand.
                let full = SharedString::from(text.clone());
                label(full.clone(), t.muted)
                    .id(("preview-metadata", f.id))
                    .relative()
                    .w_full()
                    .flex_none()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .child(self.ax.text(text.clone(), Role::Label))
                    .when(
                        self.scope_active(f.id) && !f.preview_state.hidden(),
                        |line| {
                            line.tooltip(move |_, cx| {
                                cx.new(|_| crate::app::actions::Hint(full.clone(), t))
                                    .into()
                            })
                        },
                    )
                    .into_any_element()
            }
            Part::Note(text) => div()
                .relative()
                .child(self.ax.text(text.clone(), Role::Label))
                .flex_none()
                .w_full()
                .text_color(t.muted)
                .text_size(px(12.))
                .child(text.clone())
                .into_any_element(),
            Part::Warning(text) => div()
                .relative()
                .child(self.ax.text(text.clone(), Role::Alert))
                .flex_none()
                .w_full()
                .text_color(t.gold)
                .child(text.clone())
                .into_any_element(),
            Part::Destination => {
                use extract::Estimate;
                let estimate = f.estimate(self.active_listing());
                let (color, role) = match estimate {
                    Estimate::Pending => (t.secondary, Role::Status),
                    Estimate::Path(_) => (t.ink, Role::Label),
                    Estimate::Invalid(_) | Estimate::Changed => (t.red, Role::Alert),
                    Estimate::Unavailable(_) => (t.gold, Role::Status),
                };
                let message = estimate.label();
                let visible = if matches!(estimate, Estimate::Path(_)) {
                    let border = if t.high_contrast && !self.shell {
                        4.
                    } else {
                        0.
                    };
                    let available = width - 2. * sheet_padding(width) - caption_width - 8. - border;
                    destination::label(message, px(available - 1.), w)
                } else {
                    message.to_owned().into()
                };
                line()
                    .child(self.ax.text(format!("预计位置  {message}"), role))
                    .items_start()
                    .child(field_label("预计位置"))
                    .child(div().flex_1().min_w_0().text_color(color).child(visible))
                    .into_any_element()
            }
            Part::Pair(name, value) => line()
                .child(self.ax.text(format!("{name}  {value}"), Role::Label))
                .items_start()
                .child(field_label(name))
                .child(div().flex_1().min_w_0().child(value.clone()))
                .into_any_element(),
            Part::Input(key, name, button) => {
                let Some(field) = f.fields.get(key) else {
                    return div().into_any_element();
                };
                Field::set_tab_stop(field, self.scope_active(f.id), cx);
                let selected = field.read(cx).focused(w);
                let invalid = f.invalid_input() == Some(*key);
                let reveal = if invalid && selected && self.scope_active(f.id) {
                    let viewport = Some((width, self.height));
                    let changed = f.error_viewport.replace(viewport) != viewport;
                    self.ax.reveal_group(&f.scroll.handle, changed)
                } else {
                    None
                };
                let mut row = line().child(field_label(name)).child(
                    col()
                        .relative()
                        .flex_1()
                        .child(field.clone())
                        .child(self.ax.target_as(
                            name.clone(),
                            Action::Focus(key),
                            selected,
                            if matches!(*key, "password" | "confirm") {
                                Role::PasswordInput
                            } else if *key == "comment" {
                                Role::MultilineTextInput
                            } else {
                                Role::TextInput
                            },
                        )),
                );
                if *key == "qa-volume" {
                    row = row.child(
                        sub("MiB", t)
                            .flex_none()
                            .relative()
                            .child(self.ax.text("分卷大小单位 MiB".into(), Role::Label)),
                    );
                }
                if let Some(pick) = button {
                    row = row.child(self.button(
                        cx,
                        Action::Pick(*pick),
                        pick.symbol(),
                        "",
                        Kind::Subtle,
                    ));
                }
                if let Some(zone) = DropZone::field(f.id, key, *button) {
                    row = zone.bind(row.rounded(px(6.)), t.tint, cx);
                }
                if invalid {
                    return col()
                        .relative()
                        .children(reveal)
                        .flex_none()
                        .w_full()
                        .gap(px(4.))
                        .child(row)
                        .child(
                            div()
                                .relative()
                                .pl(px(caption_width + 8.))
                                .w_full()
                                .text_size(px(12.))
                                .text_color(t.red)
                                .child(f.error.clone())
                                .child(self.ax.text(f.error.clone(), Role::Alert)),
                        )
                        .into_any_element();
                }
                row.into_any_element()
            }
            Part::Choice(id, name) => {
                let id = *id;
                let action = Action::Choose(id);
                line()
                    .child(field_label(name))
                    .child(
                        row()
                            .id(SharedString::from(format!("choice-{id}")))
                            .relative()
                            .flex_1()
                            .h(px(33.))
                            .gap(px(8.))
                            .px(px(10.))
                            .border_1()
                            .border_color(t.edge)
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(move |e| e.bg(t.surface))
                            .focus(move |e| e.border_color(t.accent))
                            .child(self.menu_anchors.track(Menu::Choice(id)))
                            .child(label(f.display(id), t.ink).flex_1())
                            .child(icon("down", 14., t.secondary))
                            .when(self.scope_active(f.id), |button| {
                                self.ax.control(
                                    button,
                                    name.clone() + " " + &f.display(id),
                                    action,
                                    false,
                                    Role::ComboBox,
                                    cx,
                                )
                            })
                            .on_click(pointer_click(cx, move |v, _, w, cx| {
                                v.act(Action::Choose(id), w, cx)
                            }))
                            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                                if matches!(e.keystroke.key.as_str(), "space" | "enter" | "down") {
                                    cx.stop_propagation();
                                    w.prevent_default();
                                    if !e.is_held
                                        && (e.keystroke.key == "down"
                                            || !e.keystroke.modifiers.modified())
                                    {
                                        v.act(Action::Choose(id), w, cx);
                                    }
                                }
                            })),
                    )
                    .into_any_element()
            }
            Part::Check(id, name) => {
                let id = *id;
                let selected = f.checked(id);
                let action = Action::Toggle(id);
                let (indicator, role) = if matches!(
                    id,
                    "advanced"
                        | "completion"
                        | "technical"
                        | "raw-benchmark"
                        | "engine-details"
                        | "atime-details"
                ) {
                    let arrow = if selected { "down" } else { "right" };
                    (
                        div().child(icon(arrow, 16., t.secondary)),
                        Role::DisclosureTriangle,
                    )
                } else {
                    (checkbox(t, selected), Role::CheckBox)
                };
                line()
                    .id(SharedString::from(format!("flag-{id}")))
                    .min_h(px(24.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .focus(move |s| s.bg(t.tint))
                    .hover(move |s| s.bg(t.surface))
                    .child(indicator)
                    .child(div().flex_1().child(name.clone()))
                    .when(self.scope_active(f.id), |button| {
                        self.ax
                            .control(button, name.clone(), action, selected, role, cx)
                    })
                    .on_click(pointer_click(cx, move |v, _, w, cx| {
                        v.act(Action::Toggle(id), w, cx)
                    }))
                    .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                            cx.stop_propagation();
                            w.prevent_default();
                            if !e.is_held && !e.keystroke.modifiers.modified() {
                                v.act(Action::Toggle(id), w, cx);
                            }
                        }
                    }))
                    .into_any_element()
            }
            Part::Button(Action::Choice("codepage", page), name, _, _) => {
                let style = if f.get("codepage") == page.as_str() {
                    Kind::Active
                } else {
                    Kind::Plain
                };
                self.button(
                    cx,
                    Action::Choice("codepage", page.clone()),
                    "",
                    name.clone(),
                    style,
                )
                .w_full()
                .justify_start()
                .into_any_element()
            }
            Part::Button(action, name, symbol, kind) => self
                .button(cx, action.clone(), symbol, name.clone(), *kind)
                .justify_start()
                .into_any_element(),
            Part::Image(image, iw, ih) => {
                let scale = ((width - 52.) / (*iw as f32).max(1.))
                    .min((self.height * 0.53) / (*ih as f32).max(1.))
                    .min(1.);
                let h = px(*ih as f32 * scale);
                let Some(image) = image.as_ref().filter(|_| !f.preview_state.hidden()) else {
                    return line().h(h).bg(t.surface).into_any_element();
                };
                line()
                    .justify_center()
                    .child(img(image.clone()).w(px(*iw as f32 * scale)).h(h))
                    .into_any_element()
            }
            Part::Buttons(items) => {
                let mut bar = line().flex_wrap().gap(px(4.));
                for (a, name, sym) in items {
                    let (name, disabled) = self.creation_shortcut(f, a, name);
                    let button = if let Some(key) =
                        disabled.or_else(|| f.inactive_shortcut(a, self.active_listing()))
                    {
                        control_enabled(t, (key, f.id), sym, name.clone(), Kind::Plain, false)
                            .child(self.ax.disabled_button(name))
                    } else {
                        self.plain(cx, a.clone(), sym, name)
                    };
                    bar = bar.child(button.h(px(30.)).px(px(7.)));
                }
                bar.into_any_element()
            }
            Part::Algorithms => self.digest_picker(f, cx).into_any_element(),
            Part::TextPreview(pane) => self.preview_body(f, pane, w, cx),
            Part::Table(text) => {
                let text = *text;
                let n = f.table_len();
                let rows = uniform_list(
                    ("data-rows", f.id),
                    n,
                    cx.processor(move |v, range: std::ops::Range<usize>, w, cx| {
                        range
                            .map(|i| v.data_row(i, text, width, w, cx).into_any_element())
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(f.sources_scroll.clone())
                .h(px(n.min(6) as f32 * f.table_row_height()))
                .w_full();
                let mut table = col().w_full().flex_none().gap(px(5.)).child(
                    f.list_scroll
                        .list(
                            ("table-scroll", f.id),
                            rows,
                            f.sources_scroll.clone(),
                            t,
                            cx,
                        )
                        .flex_none(),
                );
                if let Some((full, visible)) = selected::detail(f, text, width, w) {
                    let label = self.ax.text(full, Role::Label);
                    table = if visible.is_empty() {
                        table.relative().child(label)
                    } else {
                        table.child(
                            div()
                                .relative()
                                .w_full()
                                .text_size(px(12.))
                                .text_color(t.secondary)
                                .child(label)
                                .child(visible),
                        )
                    };
                }
                table.into_any_element()
            }
            Part::Sources => self.sources_area(f, width, cx),
        }
    }
    fn data_row(
        &self,
        i: usize,
        text: RowText,
        width: f32,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.t;
        let row = col()
            .id(("report-row", i))
            .relative()
            .h(px(46.))
            .w_full()
            .justify_center()
            .rounded(px(6.))
            .px(px(9.))
            .gap(px(1.))
            .cursor_pointer();
        let Some(f) = self.form.as_ref() else {
            return row;
        };
        if matches!(f.kind, FormType::Folders(_)) {
            return self.folder_row(f, i, cx);
        }
        if matches!(f.kind, FormType::Maintenance("codepage")) {
            return self.codepage_row(f, i, width, w, cx);
        }
        if let Some(item) = f.conflicts.get(i) {
            return self.conflict_row(f, i, item, width, w, cx);
        }
        let Some((name, value)) = f.table_row(i) else {
            return row;
        };
        let name = name.as_ref();
        let value = value.as_ref();
        if let Some(items) = f.recovery.as_deref() {
            return self.recovery_row(f, items, i, name, value, cx);
        }
        let selected = f.selected == Some(i);
        let vault = matches!(f.kind, FormType::Vault);
        let impact = f.impact.is_some();
        let folder = value.ends_with('/');
        let subtitle = if impact {
            // A nested path disambiguates equal leaf names. At the archive
            // root it repeats the title, including for implicit directories.
            name != value.strip_suffix('/').unwrap_or(value)
        } else {
            !name
                .strip_suffix(value)
                .is_some_and(|prefix| prefix.ends_with("    "))
                || value.chars().take(31).count() > 30
        };
        row.when(selected, |e| e.bg(t.tint))
            .when(impact, |e| {
                e.pl(px(39.)).child(
                    div()
                        .absolute()
                        .left(px(9.))
                        .top(px(13.))
                        .child(file_icon(value, folder, 20., t, cx)),
                )
            })
            .when(!selected, |e| e.hover(move |s| s.bg(t.surface)))
            .when(vault, |e| e.pr(px(36.)))
            .when(vault && selected, |e| {
                e.child(
                    div()
                        .absolute()
                        .right(px(10.))
                        .top(px(15.))
                        .child(icon("check", 16., t.accent)),
                )
            })
            .child(fixed_text(
                if f.extraction_rows().is_some() || matches!(text, RowText::Location) {
                    file_label::display_name(&caption(name), row_width(width), w)
                } else {
                    caption(name).into()
                },
                if selected { t.accent } else { t.ink },
            ))
            .when(subtitle, |row| {
                let subtitle: SharedString = caption(text.subtitle(value)).into();
                let shown =
                    if text.path_label(&f.kind) && Path::new(subtitle.as_ref()).is_absolute() {
                        display_path(subtitle, row_width(width), w)
                    } else {
                        subtitle
                    };
                row.child(sub(shown, t).when(f.checked("hash-report"), |line| {
                    line.font_family("Consolas").text_color(if selected {
                        t.accent
                    } else {
                        t.secondary
                    })
                }))
            })
            .when(
                f.checked("hash-report") || f.checked("manifest-report"),
                |e| e.child(self.ax.text_in(f.id, caption(value), Role::Label)),
            )
            .child(self.ax.target_in(
                f.id,
                if impact {
                    let kind = if folder { "文件夹" } else { "文件" };
                    format!("{kind}  {}", caption(value))
                } else {
                    name.to_owned()
                },
                Action::Inspect(i),
                selected,
                accesskit::Role::ListBoxOption,
            ))
            .on_click(cx.listener(move |v, _, w, cx| v.act(Action::Inspect(i), w, cx)))
    }
}
