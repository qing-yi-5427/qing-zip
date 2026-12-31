//! A read-only virtual document owns one tab stop and a pair of text
//! offsets. Neither the row count nor selection length adds GPUI entities.
use super::{TextView, selection::Selection};
use crate::app::forms::*;
use accesskit::Role;
use std::ops::Range;
use std::time::Instant;

mod keyboard;
mod pointer;

const ROW: f32 = 22.;
const PAD: f32 = 10.;
const FONT: &str = "Consolas";
const SIZE: f32 = 13.;

pub(in crate::app::forms) struct TextPane {
    pub(in crate::app::forms) view: Arc<TextView>,
    pub(in crate::app::forms) focus: FocusHandle,
    selection: Selection,
    /// An offset at a soft break belongs to both adjacent rows.
    trailing: bool,
    drag_at: Option<Point<Pixels>>,
    last_tick: Option<Instant>,
}

impl TextPane {
    pub(in crate::app::forms) fn new(view: Arc<TextView>, cx: &App) -> Box<Self> {
        Box::new(Self {
            view,
            focus: cx.focus_handle().tab_stop(true),
            selection: Selection::default(),
            trailing: false,
            drag_at: None,
            last_tick: None,
        })
    }

    pub(in crate::app::forms) fn copy_label(&self) -> &'static str {
        if self.selection.span().is_empty() {
            "复制文本"
        } else {
            "复制所选文本"
        }
    }

    fn row(&self) -> usize {
        let row = self.view.row_for(self.selection.head());
        if self.trailing {
            row.saturating_sub(1)
        } else {
            row
        }
    }

    fn at_end(&mut self, row: usize) {
        self.trailing = row < self.view.row_for(self.selection.head());
    }

    fn shape(&self, row: usize, w: &Window) -> ShapedLine {
        let text = self.view.line(row);
        let mut run = w.text_style().to_run(text.len());
        run.font = gpui::font(FONT);
        w.text_system()
            .shape_line(text.into(), px(SIZE), &[run], None)
    }

    fn caret_x(&self, w: &Window) -> Pixels {
        let row = self.row();
        self.shape(row, w)
            .x_for_index(self.view.display_offset(row, self.selection.head()))
    }
}

impl Form {
    pub(in crate::app::forms) fn text_pane(&self) -> Option<&TextPane> {
        if !matches!(self.kind, FormType::Preview) {
            return None;
        }
        self.lines.iter().find_map(|line| match &line.part {
            Part::TextPreview(pane) => Some(pane.as_ref()),
            _ => None,
        })
    }

    pub(in crate::app::forms) fn text_pane_mut(&mut self) -> Option<&mut TextPane> {
        self.lines.iter_mut().find_map(|line| match &mut line.part {
            Part::TextPreview(pane) => Some(pane.as_mut()),
            _ => None,
        })
    }
}

impl Work {
    pub(in crate::app::forms) fn copy_preview(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (reader, _) = self.preview_request(cx)?;
        let (f, _) = self.preview_owner()?;
        let pane = f
            .text_pane()
            .filter(|_| !f.busy && !f.preview_state.hidden())
            .ok_or("请先完成文本预览。")?;
        let view = pane.view.clone();
        let range = pane.selection.copy_range(&view);
        let focused = pane.focus.is_focused(w);
        let expected = f.get("preview-policy").to_owned();
        self.clear_form_notice(f.id);
        let generation = clipboard::reserve(self.hwnd, cx)?;
        self.commit_dialog(
            w,
            cx,
            move || {
                // A failed check invalidates the displayed data as well.
                // Return it to this exact sheet, not the generic error path.
                Ok(reader
                    .verify_policy(&expected)
                    .and_then(|()| view.copy_text(range))
                    .map(|text| generation.prepare_text(text)))
            },
            move |v, result, w, cx| {
                let text = match result {
                    Ok(text) => text,
                    Err(error) => {
                        if let Some(f) = v.form.as_mut() {
                            f.expire(error, w);
                        }
                        return;
                    }
                };
                if !generation.current(cx) {
                    return;
                }
                let current = v.preview_owner().and_then(|(f, _)| {
                    f.text_pane()
                        .filter(|_| !f.preview_state.hidden())
                        .ok_or_else(|| "请在核验完成后重新复制。".to_owned())
                });
                match current {
                    Ok(pane) => {
                        if focused {
                            w.focus(&pane.focus);
                        }
                        match text.and_then(|prepared| prepared.publish(v.hwnd, cx)) {
                            Ok(()) => v.announce_form("已复制预览文本。", cx),
                            Err(error) => v.error(error, cx),
                        }
                    }
                    Err(error) => v.error(error, cx),
                }
            },
        );
        Ok(())
    }

    fn text_target(&mut self, scope: u64) -> Option<(UniformListScrollHandle, &mut TextPane)> {
        if self.closing || !self.scope_active(scope) {
            return None;
        }
        let f = self
            .form
            .as_mut()
            .filter(|f| !f.busy && !f.preview_state.hidden())?;
        Some((f.sources_scroll.clone(), f.text_pane_mut()?))
    }

    pub(in crate::app::forms) fn preview_body(
        &self,
        f: &Form,
        pane: &TextPane,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.t;
        let h = pane.view.viewport_height(
            self.height,
            f.fields.contains_key("password"),
            !f.error.is_empty(),
        );
        if f.preview_state.hidden() {
            return div()
                .w_full()
                .flex_none()
                .h(px(h))
                .bg(t.surface)
                .into_any_element();
        }
        let scope = f.id;
        let active = !f.busy && self.scope_active(scope);
        let focused = active && pane.focus.is_focused(w);
        let view = pane.view.clone();
        let span = pane.selection.span();
        let caret = (focused && span.is_empty()).then(|| (pane.row(), pane.caret_x(w)));
        let lines = uniform_list(
            ("preview-text", scope),
            view.len(),
            cx.processor(move |v, range: Range<usize>, _, _| {
                range
                    .map(|i| {
                        let mut text = view.line(i);
                        let label = v.ax.text_in(scope, text.clone(), Role::Label);
                        let highlight = view.highlight(i, &span, &mut text);
                        let line = div()
                            .relative()
                            .w_full()
                            .h(px(ROW))
                            .px(px(PAD))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_family(FONT)
                            .line_height(px(ROW))
                            .text_size(px(SIZE))
                            .child(label);
                        let line = if let Some(range) = highlight {
                            let style = HighlightStyle {
                                color: Some(t.on_fill),
                                background_color: Some(t.fill),
                                ..Default::default()
                            };
                            line.child(StyledText::new(text).with_highlights([(range, style)]))
                        } else {
                            line.child(text)
                        };
                        line.when_some(caret.filter(|(row, _)| *row == i), |e, (_, x)| {
                            e.child(
                                div()
                                    .absolute()
                                    .left(px(PAD) + x)
                                    .top(px(2.))
                                    .w(px(1.4))
                                    .h(px(ROW - 4.))
                                    .bg(t.accent),
                            )
                        })
                        .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(f.sources_scroll.clone())
        .w_full()
        .h(px(h))
        .bg(t.surface);
        f.list_scroll
            .list(
                ("preview-scroll", scope),
                lines,
                f.sources_scroll.clone(),
                t,
                cx,
            )
            .flex_none()
            .when(active, |area| {
                area.track_focus(&pane.focus)
                    .cursor(CursorStyle::IBeam)
                    .child(self.ax.focus_target(
                        "预览正文".into(),
                        Action::Dialog("preview-text"),
                        false,
                        Role::Document,
                        pane.focus.clone(),
                    ))
                    .when(focused, |e| {
                        e.child(div().absolute().inset_0().border_1().border_color(t.accent))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e, w, cx| v.press_text(scope, e, w, cx)),
                    )
                    .child(Self::text_capture(scope, cx))
                    .on_key_down(cx.listener(move |v, e, w, cx| v.text_key(scope, e, w, cx)))
            })
            .into_any_element()
    }
}
