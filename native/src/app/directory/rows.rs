use super::*;
use qing_model::{Row, display_time};

/// Compact tiles reserve the final extension without shaping the name twice.
/// GPUI measures the actual glyphs and uses this suffix only on overflow.
fn tile_suffix(row: Row<'_>, width: f32) -> Option<SharedString> {
    if row.is_dir || width < 56. || row.leaf.len() as f32 * 14. <= width {
        return None;
    }
    let ext = row.extension();
    let limit = if width < 94. { 4 } else { 8 };
    if ext.is_empty()
        || ext.len() > limit
        || ext.len() + 1 == row.leaf.len()
        || !ext.bytes().all(|ch| ch.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(format!("…{ext}").into())
}

fn cell_value(r: Row<'_>, key: Column) -> String {
    let e = r.entry;
    match key {
        Column::Name => caption(r.leaf),
        Column::Type if r.is_dir => "文件夹".into(),
        Column::Type => match r.type_label() {
            "" => "文件".into(),
            label => caption(&label.to_uppercase()),
        },
        Column::Size | Column::PackedSize if r.is_dir => String::new(),
        Column::Size => r.size.map(bytes).unwrap_or_else(|| "未知".into()),
        Column::PackedSize if r.shared_compression() => "共享压缩".into(),
        Column::PackedSize => r.packed_size.map(bytes).unwrap_or_else(|| "未提供".into()),
        Column::Encrypted => if r.encrypted { "是" } else { "否" }.into(),
        Column::Modified => e.map(|e| display_time(&e.modified)).unwrap_or_default(),
        Column::Created => e.map(|e| display_time(&e.created)).unwrap_or_default(),
        Column::Accessed => e.map(|e| display_time(&e.accessed)).unwrap_or_default(),
        Column::Method => e.map(|e| caption(&e.method)).unwrap_or_default(),
        Column::Attributes => e.map(|e| caption(&e.attributes)).unwrap_or_default(),
        Column::Comment => e.map(|e| caption(&e.comment)).unwrap_or_default(),
        Column::Crc => e.map(|e| caption(&e.crc)).unwrap_or_default(),
    }
}

/// Bind a physical press to the view and member that were painted at the
/// hit position. Checking the member requires no allocation.
#[derive(Clone, Copy)]
struct RowHit {
    owner: navigation::Target,
    index: usize,
    member: usize,
    icons: bool,
}

impl RowHit {
    fn current(self, work: &Work) -> bool {
        work.pointer_list(self.owner, self.icons)
            .and_then(|b| b.row_with_id(self.index))
            .is_some_and(|(id, _)| id == self.member)
    }
}

impl Work {
    /// Only a new physical press may use the live selection on a still
    /// visible projection. Commands retain the complete original Target.
    pub(super) fn pointer_list(&self, owner: navigation::Target, icons: bool) -> Option<&Browser> {
        if !self.columns_interactive() || self.drag.active() {
            return None;
        }
        let tab = self.tab()?;
        (tab.icons == icons && owner.same_ready_projection(tab.target())).then(|| tab.browser())
    }

    fn entry(
        &self,
        hit: RowHit,
        selected: bool,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.t;
        let i = hit.index;
        row()
            .id(("entry", i))
            .group("archive-entry")
            .relative()
            .cursor(CursorStyle::Arrow)
            .rounded(px(6.))
            .when(selected, |e| e.bg(t.selection))
            .when(!selected, |e| e.hover(move |s| s.bg(t.surface)))
            .when(focused, |e| {
                e.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(t.accent),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    if hit.current(v) {
                        v.begin_gesture(i, e, w, cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left)
                    && matches!(v.drag, dragging::Gesture::Checking { .. })
                    && hit.current(v)
                {
                    v.extend_checks(i, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    if !hit.current(v) {
                        return;
                    }
                    v.focus_list(w, cx);
                    let Some(tab) = v.tab_mut().filter(|t| !t.pending) else {
                        return;
                    };
                    tab.browser_mut().context_select(i);
                    v.menu(Menu::Selection, e.position, w, cx);
                }),
            )
    }
    fn entry_check(
        &self,
        hit: RowHit,
        name: &str,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let i = hit.index;
        row()
            .id(("select", i))
            .relative()
            .flex_none()
            .justify_center()
            .cursor_pointer()
            .child(checkbox(self.t, selected))
            .child(self.ax.target_in(
                0,
                format!("选择 {}", caption(name)),
                Action::ToggleSelection(hit.owner, i),
                selected,
                accesskit::Role::CheckBox,
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    if !hit.current(v) {
                        return;
                    }
                    // The check box consumes the press before the row's
                    // gesture handler can claim focus from queued opens.
                    v.pending.chosen();
                    v.focus_list(w, cx);
                    v.begin_checks(i, e.modifiers.shift);
                    cx.notify();
                }),
            )
    }

    pub(super) fn detail(
        &self,
        i: usize,
        fields: &Layout,
        cursor: Option<usize>,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.t;
        let line = row()
            .w_full()
            .h(px(t.row_height(self.prefs.density == "compact")))
            .px(px(8.))
            .py(px(1.));
        let Some(tab) = self.tab() else { return line };
        let b = tab.browser();
        let Some((member, r)) = b.row_with_id(i) else {
            return line;
        };
        let selected = b.selected(i);
        let target = tab.target();
        let hit = RowHit {
            owner: target,
            index: i,
            member,
            icons: false,
        };
        let show_path = b.flat() || !b.query().is_empty();
        let name_room = fields
            .fields
            .iter()
            .find(|spec| spec.id == Column::Name)
            .map_or(0., |spec| {
                (spec.width as f32 - if r.encrypted { 62. } else { 40. }).max(1.)
            });
        let check = self
            .entry_check(hit, r.name, selected, cx)
            .w(px(38.))
            .h_full();
        let entry = self
            .entry(hit, selected, cursor == Some(i), cx)
            .size_full()
            .child(check)
            .when(
                self.scope_active(0) && (show_path || r.leaf.len() as f32 * 14. > name_room),
                |el| {
                    let path = SharedString::from(caption(r.name));
                    el.tooltip(move |_, cx| cx.new(|_| actions::Hint(path.clone(), t)).into())
                },
            );
        let entry = fields.render(entry, |spec| {
            let key = spec.id;
            let text = cell_value(r, key);
            let mut cell = row()
                .w(px(spec.width as f32))
                .px(px(6.))
                .flex_none()
                .gap(px(9.))
                .overflow_hidden();
            if key == Column::Name {
                let parent = (show_path && name_room >= 128.)
                    .then(|| r.name.trim_end_matches('/').rsplit_once('/'))
                    .flatten()
                    .map(|p| p.0);
                let reserve = parent.map_or(name_room, |p| {
                    let estimate = p
                        .chars()
                        .take(32)
                        .map(|ch| if ch.is_ascii() { 7. } else { 12. })
                        .sum::<f32>();
                    (name_room - 9. - estimate.min(name_room * 0.36)).max(84.)
                });
                // Flex children can be measured once at their full content
                // width before the final column clips them. Fit long names
                // against the actual space left by the icon and lock.
                let name = if (text.len() + 1) as f32 * 13. > reserve {
                    file_label::display_name(&text, px((reserve - 2.).max(1.)), w)
                } else {
                    text.into()
                };
                cell = cell
                    .child(file_icon(r.leaf, r.is_dir, 19., t, cx))
                    .child(fixed_text(name, t.ink).max_w(px(reserve)).flex_none())
                    .when(r.encrypted, |e| e.child(icon("lock", 13., t.gold)));
                if let Some(p) = parent {
                    cell = cell.child(sub(caption(p), t).flex_shrink());
                }
            } else {
                cell = cell
                    .when(matches!(key, Column::Size | Column::PackedSize), |e| {
                        e.justify_end().pr(px(15.))
                    })
                    .child(
                        label(text, t.secondary)
                            .font_family("Segoe UI")
                            .text_size(px(13.)),
                    );
            }
            cell
        });
        line.child(entry.child(self.ax.archive_item(
            (!tab.pending).then_some(Action::Select(target, i)),
            r,
            i,
            b.len(),
            selected,
            cursor == Some(i),
        )))
    }
    pub(super) fn tiles(
        &self,
        n: usize,
        columns: usize,
        cursor: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.t;
        let Some(tab) = self.tab() else { return row() };
        let b = tab.browser();
        let h = tab.icon_size as f32;
        let width = (self.body_width() - 24.) / columns as f32 - 4.;
        let inset = if h < 112. { 3. } else { 7. };
        let label_width = (width - 2. * inset).max(1.);
        let mut tiles = row().w_full().h(px(h)).px(px(12.)).py(px(4.)).gap(px(4.));
        let target = tab.target();
        let show_parent = h >= 112. && (b.flat() || !b.query().is_empty());
        for i in n * columns..((n + 1) * columns).min(b.len()) {
            let (member, r) = b.row_with_id(i).unwrap();
            let hit = RowHit {
                owner: target,
                index: i,
                member,
                icons: true,
            };
            let selected = b.selected(i);
            let parent = show_parent
                .then(|| r.name.trim_end_matches('/').rsplit_once('/'))
                .flatten()
                .map(|p| p.0);
            let preview = (h - if show_parent { 60. } else { 42. })
                .min(h * 0.63)
                .min(161.);
            let path = SharedString::from(caption(r.name));
            let error = self
                .gallery
                .error(r.name)
                .map(|error| format!("缩略图不可用    {}    ·    {}", caption(error), path));
            let tile = self
                .entry(hit, selected, cursor == Some(i), cx)
                .h_full()
                .w(px(width))
                .flex_col()
                .justify_center()
                .gap(px(if h < 112. { 4. } else { 7. }))
                .px(px(inset))
                .child(
                    row()
                        .h(px(preview))
                        .w_full()
                        .justify_center()
                        .flex_none()
                        .child(if let Some(pixels) = self.gallery.get(r.name) {
                            img(pixels)
                                .object_fit(ObjectFit::Contain)
                                .size(px(preview))
                                .flex_none()
                                .rounded(px(4.))
                                .into_any_element()
                        } else {
                            file_icon(
                                r.leaf,
                                r.is_dir,
                                (h * 0.46).clamp(30., 98.).min(preview),
                                t,
                                cx,
                            )
                            .into_any_element()
                        }),
                )
                .child(
                    col()
                        .w(px(label_width))
                        .h(px(if show_parent { 34. } else { 18. }))
                        .flex_none()
                        .items_center()
                        .child(
                            label(caption(r.leaf), t.ink)
                                .w(px(label_width))
                                .when_some(tile_suffix(r, label_width), |el, suffix| {
                                    el.text_overflow(gpui::TextOverflow::Truncate(suffix))
                                })
                                .text_center()
                                .line_height(px(18.))
                                .text_size(px(12.)),
                        )
                        .when_some(parent, |e, p| {
                            e.child(
                                label(caption(p), t.muted)
                                    .w(px(label_width))
                                    .text_center()
                                    .line_height(px(16.))
                                    .text_size(px(11.)),
                            )
                        }),
                )
                .when(r.encrypted, |e| {
                    e.child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .right(px(6.))
                            .child(icon("lock", 13., t.gold)),
                    )
                })
                .when_some(error.as_ref(), |e, reason| {
                    e.child(
                        div()
                            .absolute()
                            .top(px(5.))
                            .right(px(if r.encrypted { 24. } else { 5. }))
                            .rounded(px(9.))
                            .bg(t.surface)
                            .p(px(2.))
                            .child(icon("info", 14., t.gold))
                            .child(self.ax.text_in(0, reason.clone(), accesskit::Role::Label)),
                    )
                })
                .child(
                    self.entry_check(hit, r.name, selected, cx)
                        .absolute()
                        .top_0()
                        .left_0()
                        .size(px(25.))
                        .when(!selected, |e| {
                            e.opacity(0.)
                                .group_hover("archive-entry", |s| s.opacity(1.))
                        }),
                )
                .child(self.ax.archive_item(
                    (!tab.pending).then_some(Action::Select(target, i)),
                    r,
                    i,
                    b.len(),
                    selected,
                    cursor == Some(i),
                ))
                .when(self.scope_active(0), |el| {
                    let hint = error.map(SharedString::from).unwrap_or(path);
                    el.tooltip(move |_, cx| cx.new(|_| actions::Hint(hint.clone(), t)).into())
                });
            tiles = tiles.child(tile);
        }
        tiles
    }
}

#[cfg(test)]
mod tests {
    use super::{cell_value, tile_suffix};
    use qing_model::{Browser, Column, Entry};
    use std::sync::Arc;

    fn member(name: &str, size: Option<u64>, packed_size: u64, method: &str) -> Entry {
        Entry {
            name: name.into(),
            is_dir: false,
            size_known: size.is_some(),
            size: size.unwrap_or_default(),
            packed_size,
            encrypted: false,
            method: method.into(),
            crc: String::new(),
            modified: String::new(),
            created: String::new(),
            accessed: String::new(),
            comment: String::new(),
            attributes: String::new(),
        }
    }

    #[test]
    fn narrow_tiles_keep_the_real_final_extension_without_changing_names() {
        let browser = Browser::new(Arc::new(vec![
            member("归档文件夹.zip/doc", Some(7), 3, "Deflate"),
            member("报价方案.pdf.ExE", Some(1), 1, "Store"),
            member("年度报表.xlsx", Some(1), 1, "Store"),
            member("应用资源.bundle", Some(1), 1, "Store"),
            member(".data", Some(1), 1, "Store"),
            member("报告.p\u{202e}d", Some(1), 1, "Store"),
        ]));
        for (name, width, suffix) in [
            ("归档文件夹.zip/", 62., None),
            ("报价方案.pdf.ExE", 62., Some("…ExE")),
            ("年度报表.xlsx", 62., Some("…xlsx")),
            ("应用资源.bundle", 62., None),
            ("应用资源.bundle", 118., Some("…bundle")),
            (".data", 62., None),
            ("报告.p\u{202e}d", 62., None),
        ] {
            let file = browser.row(browser.position(name).unwrap()).unwrap();
            let actual = tile_suffix(file, width).map(|value| value.to_string());
            assert_eq!(actual.as_deref(), suffix, "{name}");
            assert_eq!(file.name, name);
        }
    }

    #[test]
    fn size_cells_distinguish_zero_unknown_missing_and_shared_streams() {
        let browser = Browser::new(Arc::new(vec![
            member("folder/child", Some(7), 3, "Deflate"),
            member("empty", Some(0), 0, "Store"),
            member("unknown", None, 0, ""),
            member("stream", None, 15, "gzip"),
            member("missing", Some(9), 0, ""),
            member("shared", Some(9), 0, "TAR + gzip"),
            member("shared-empty", Some(0), 0, "TAR + gzip"),
        ]));
        for (name, size, packed) in [
            ("folder/", "", ""),
            ("empty", "0 B", "0 B"),
            ("unknown", "未知", "未提供"),
            ("stream", "未知", "15 B"),
            ("missing", "9 B", "未提供"),
            ("shared", "9 B", "共享压缩"),
            ("shared-empty", "0 B", "共享压缩"),
        ] {
            let row = browser.row(browser.position(name).unwrap()).unwrap();
            assert_eq!(cell_value(row, Column::Size), size, "{name}");
            assert_eq!(cell_value(row, Column::PackedSize), packed, "{name}");
        }
    }

    #[test]
    fn metadata_cells_keep_each_field_and_never_borrow_child_metadata() {
        let mut browser = Browser::new(Arc::new(vec![Entry {
            encrypted: true,
            crc: "00ABCDEF".into(),
            modified: "2022-10-10".into(),
            created: "2021-03-01".into(),
            accessed: "2023-07-06".into(),
            attributes: "RH".into(),
            comment: "line\nbreak".into(),
            ..member("folder/report.txt", Some(42), 11, "Deflate")
        }]));
        let dir = browser.row(0).unwrap();
        assert_eq!(cell_value(dir, Column::Type), "文件夹");
        assert_eq!(cell_value(dir, Column::Encrypted), "否");
        for key in [
            Column::Crc,
            Column::Method,
            Column::Attributes,
            Column::Comment,
        ] {
            assert_eq!(cell_value(dir, key), "", "{key:?}");
        }

        assert!(browser.enter("folder/"));
        let file = browser.row(0).unwrap();
        for (key, expected) in [
            (Column::Name, "report.txt"),
            (Column::Type, "TXT"),
            (Column::Size, "42 B"),
            (Column::PackedSize, "11 B"),
            (Column::Modified, "2022-10-10"),
            (Column::Created, "2021-03-01"),
            (Column::Accessed, "2023-07-06"),
            (Column::Crc, "00ABCDEF"),
            (Column::Method, "Deflate"),
            (Column::Encrypted, "是"),
            (Column::Attributes, "RH"),
            (Column::Comment, "line\u{fffd}break"),
        ] {
            assert_eq!(cell_value(file, key), expected, "{key:?}");
        }
    }
}
