//! GPUI text fields with a shared Windows IME and Unicode buffer. Only
//! explicitly opted-in document fields support multiple lines.
mod buffer;
mod edit;
mod ime;
mod memo;
pub(super) mod menu;
mod path;
pub use path::display_path;

use super::*;
use buffer::Buffer;
use edit::Edit;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FieldEvent {
    Changed,
    Submit,
    Escape,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Placement {
    Form,
    Inline,
    WorkspaceFilter,
}

pub struct Field {
    focus: FocusHandle,
    buffer: Buffer,
    undo: Vec<Buffer>,
    redo: Vec<Buffer>,
    last: Option<(ShapedLine, Bounds<Pixels>)>,
    offset: Pixels,
    hint: SharedString,
    address: bool,
    memo: Option<Box<memo::Memo>>,
    fold: Option<path::Fold>,
    masked: bool,
    private: bool,
    rejected: Option<&'static str>,
    dismiss_error: Option<Task<()>>,
    selecting: bool,
    placement: Placement,
    colors: Palette,
}

impl EventEmitter<FieldEvent> for Field {}
impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Field {
    pub fn new(
        cx: &mut App,
        value: impl Into<String>,
        hint: impl Into<SharedString>,
        secret: bool,
        t: Palette,
    ) -> Entity<Self> {
        let mut buffer = Buffer::default();
        buffer.set(value.into());
        let hint = hint.into();
        cx.new(|cx| Self {
            focus: cx.focus_handle().tab_stop(true),
            buffer,
            undo: vec![],
            redo: vec![],
            last: None,
            offset: px(0.),
            hint,
            address: false,
            memo: None,
            fold: None,
            masked: secret,
            private: secret,
            rejected: None,
            dismiss_error: None,
            selecting: false,
            placement: Placement::Form,
            colors: t,
        })
    }
    /// Keep composition, selection and undo state while a modal covers an
    /// editor. Changing only the handle's tab stop avoids remounting it.
    pub fn set_tab_stop(field: &Entity<Self>, enabled: bool, cx: &mut App) {
        if field.read(cx).focus.tab_stop != enabled {
            field.update(cx, |editor, cx| {
                editor.focus = editor.focus.clone().tab_stop(enabled);
                cx.notify();
            });
        }
    }
    pub fn as_address(&mut self) {
        self.address = !self.private;
    }
    pub fn multiline(&mut self) {
        if !self.private && !self.address && self.placement == Placement::Form {
            self.memo = Some(Box::default());
        }
    }
    pub fn inline(&mut self) {
        self.placement = Placement::Inline;
    }
    /// Inline search in a tabbed window. Let the workspace handle Ctrl+Tab
    /// after the editor's own context menu and composition checks.
    pub fn workspace_filter(&mut self) {
        self.placement = Placement::WorkspaceFilter;
    }
    pub fn value(&self) -> &str {
        &self.buffer.text
    }
    pub fn set(&mut self, s: impl Into<String>, cx: &mut Context<Self>) {
        self.rejected = None;
        Self::dismiss_menu(cx);
        self.buffer.set(s.into());
        self.invalidate_layout();
        self.undo.clear();
        self.redo.clear();
        self.offset = px(0.);
        cx.notify();
    }
    /// Results describe committed text. There may already be an uncommitted
    /// IME conversion for the next search, invisible to the worker.
    pub fn sync_result(field: &Entity<Self>, text: &str, cx: &mut App) {
        if field.read(cx).buffer.needs_sync(text) {
            field.update(cx, |s, c| s.set(text, c));
        }
    }

    /// Keep a select-all gesture when a background name check suggests a
    /// suffix. A caret inside the text or an IME composition wins.
    pub fn suggest(&mut self, old: &str, next: &str, cx: &mut Context<Self>) -> bool {
        let selection = self.buffer.range();
        let all = selection == (0..old.len());
        if self.value() != old
            || self.buffer.mark.is_some()
            || self.selecting
            || (!all && selection != (old.len()..old.len()))
        {
            return false;
        }
        self.set(next, cx);
        if all {
            self.buffer.anchor = 0;
        }
        true
    }
    pub fn theme(&mut self, t: Palette, cx: &mut Context<Self>) {
        if self.colors != t {
            self.colors = t;
            cx.notify();
        }
    }
    pub fn reveal(&mut self, reveal: bool, cx: &mut Context<Self>) {
        if self.private {
            self.masked = !reveal;
            cx.notify()
        }
    }
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>, all: bool) {
        window.focus(&self.focus);
        if let Some(memo) = &mut self.memo {
            memo.follow(false);
        }
        if all {
            self.buffer.anchor = 0;
            self.buffer.head = self.buffer.text.len();
        }
        cx.notify();
    }
    /// Limit the initial select-all on a suggested filename to the stem.
    /// A later edit, pointer selection or IME composition always wins.
    pub fn select_prefix(&mut self, end: usize, cx: &mut Context<Self>) {
        if !self.private
            && !self.selecting
            && self.buffer.mark.is_none()
            && self.buffer.range() == (0..self.buffer.text.len())
            && self.buffer.text.is_char_boundary(end)
        {
            self.buffer.anchor = 0;
            self.buffer.head = end;
            cx.notify();
        }
    }

    pub fn focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }
    pub fn composing(&self) -> bool {
        self.buffer.mark.is_some()
    }

    fn snapshot(&mut self) {
        if self.private || self.buffer.mark.is_some() {
            return;
        }
        if self.undo.len() >= 64 {
            self.undo.remove(0);
        }
        self.undo.push(self.buffer.clone());
        self.redo.clear();
    }
    fn accept<'a>(
        &mut self,
        s: &'a str,
        paste: bool,
        range: Option<std::ops::Range<usize>>,
        cx: &mut Context<Self>,
    ) -> Option<&'a str> {
        let replaced = range
            .map(|r| self.buffer.native(r))
            .or_else(|| self.buffer.mark.clone())
            .unwrap_or_else(|| self.buffer.range());
        let retained = self.buffer.text.len().saturating_sub(replaced.len());
        let accepted = if self.memo.is_some() {
            memo::accepted(s, retained)
        } else {
            single_line(s, paste, retained)
        };
        match accepted {
            Ok(text) => {
                self.rejected = None;
                Some(text)
            }
            Err(reason) => {
                self.reject(reason, cx);
                None
            }
        }
    }
    fn reject(&mut self, reason: &'static str, cx: &mut Context<Self>) {
        self.rejected = Some(reason);
        self.dismiss_error = Some(cx.spawn(async |this, cx| {
            Timer::after(std::time::Duration::from_secs(3)).await;
            let _ = this.update(cx, |v, cx| {
                v.rejected = None;
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn invalidate_layout(&mut self) {
        if let Some(memo) = &mut self.memo {
            memo.edited();
        }
    }
    fn changed(&mut self, cx: &mut Context<Self>) {
        Self::dismiss_menu(cx);
        self.invalidate_layout();
        self.rejected = None;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }
    fn insert(&mut self, s: &str, cx: &mut Context<Self>) {
        self.snapshot();
        self.buffer.replace(None, s, false, None);
        self.changed(cx);
    }
    fn keyboard(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let m = key.modifiers;
        if self.composing() {
            return;
        }
        if self.menu_key(event, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        if let Some(command) = Edit::shortcut(&key.key, m) {
            self.edit(command, window, cx);
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if event.is_held && matches!(key.key.as_str(), "enter" | "escape" | "tab") {
            cx.stop_propagation();
            return;
        }
        if let Some(memo) = &mut self.memo {
            let k = key.key.as_str();
            if matches!(k, "home" | "end" | "up" | "down" | "pageup" | "pagedown")
                && !m.control
                && !m.alt
            {
                memo.navigate(&mut self.buffer, k, m, window, self.colors.ink);
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            memo.follow(false);
        }
        let b = &mut self.buffer;
        match key.key.as_str() {
            "backspace" | "delete" => {
                self.snapshot();
                let b = &mut self.buffer;
                if b.head == b.anchor {
                    b.anchor = b.adjacent(key.key == "delete", m.control);
                }
                b.replace(None, "", false, None);
                self.changed(cx);
            }
            "home" => b.move_to(0, m.shift),
            "end" => b.move_to(b.text.len(), m.shift),
            "left" | "right" if !m.alt => {
                let right = key.key == "right";
                let i = if m.shift || b.head == b.anchor {
                    b.adjacent(right, m.control)
                } else if right {
                    b.range().end
                } else {
                    b.range().start
                };
                b.move_to(i, m.shift);
            }
            "enter" if self.rejected.is_some() => {}
            "enter" if self.memo.is_some() && !m.control => {
                if let Some(value) = self.accept("\r\n", false, None, cx) {
                    self.insert(value, cx);
                }
            }
            "enter" => cx.emit(FieldEvent::Submit),
            "escape" => cx.emit(FieldEvent::Escape),
            "tab" if self.placement == Placement::WorkspaceFilter && m.control => return,
            "tab" => {
                if m.shift {
                    window.focus_prev()
                } else {
                    window.focus_next()
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
        cx.notify();
    }
    fn position(&self, p: Point<Pixels>) -> (usize, bool) {
        match &self.memo {
            Some(memo) => memo.hit(p, self.value().len()),
            None => (self.hit(p.x), false),
        }
    }
    fn point_to(&mut self, point: Point<Pixels>, extend: bool) {
        let (i, trailing) = self.position(point);
        if let Some(memo) = &mut self.memo {
            memo.follow(trailing);
        }
        self.buffer.move_to(i, extend);
    }
    fn hit(&self, x: Pixels) -> usize {
        let Some((line, bounds)) = &self.last else {
            return 0;
        };
        let index = line.closest_index_for_x(x - bounds.left() + self.offset);
        self.buffer.underlying(
            self.fold.map_or(index, |fold| fold.source(index)),
            self.masked,
        )
    }
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.memo.is_some() {
            self.paint_memo(bounds, window, cx);
            return;
        }
        let b = &self.buffer;
        let active = self.focus.is_focused(window);
        let t = self.colors;
        let style = window.text_style();
        let empty = b.text.is_empty();
        let text: SharedString = if empty {
            self.hint.clone()
        } else if self.masked {
            "•".repeat(b.text.chars().count()).into()
        } else {
            b.text.clone().into()
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let shape = |text: SharedString| {
            let run = TextRun {
                len: text.len(),
                font: style.font(),
                color: if empty { t.muted } else { t.ink },
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(text, font_size, &[run], None)
        };
        let available = (bounds.size.width - px(3.)).max(px(1.));
        let mut line = shape(text);
        self.fold = if self.address && !active && !empty && b.mark.is_none() {
            path::compact(&mut line, available, shape)
        } else {
            None
        };
        let pos = |i| {
            line.x_for_index(
                self.fold
                    .map_or_else(|| b.displayed(i, self.masked), |fold| fold.display(i)),
            )
        };
        let caret = pos(b.head);
        self.offset = (caret - available)
            .max(self.offset.min(caret))
            .min((line.width - available).max(px(0.)))
            .max(px(0.));
        let origin = point(bounds.left() - self.offset, bounds.top());
        window.handle_input(
            &self.focus,
            ElementInputHandler::new(bounds, cx.entity()),
            cx,
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if active && b.head != b.anchor {
                let r = b.range();
                window.paint_quad(fill(
                    Bounds::new(
                        point(origin.x + pos(r.start), origin.y),
                        size(pos(r.end) - pos(r.start), bounds.size.height),
                    ),
                    t.selection,
                ));
            }
            let _ = line.paint(origin, bounds.size.height, window, cx);
            if let Some(r) = &b.mark {
                window.paint_quad(fill(
                    Bounds::new(
                        point(origin.x + pos(r.start), bounds.bottom() - px(2.)),
                        size(pos(r.end) - pos(r.start), px(1.)),
                    ),
                    t.accent,
                ));
            }
            if active && b.head == b.anchor && window.is_window_active() {
                window.paint_quad(fill(
                    Bounds::new(
                        point(origin.x + caret, origin.y + px(1.)),
                        size(px(1.4), bounds.size.height - px(2.)),
                    ),
                    t.accent,
                ));
            }
        });
        self.last = Some((line, bounds));
    }
}
/// Clipboard applications often include the last CRLF in the selection.
/// Never turn several lines into a different path, password or digest.
fn single_line(s: &str, paste: bool, retained: usize) -> Result<&str, &'static str> {
    let value = if paste {
        s.strip_suffix("\r\n")
            .or_else(|| s.strip_suffix(['\r', '\n']))
            .unwrap_or(s)
    } else {
        s
    };
    if (value.is_empty() && !s.is_empty())
        || value.contains(['\r', '\n', '\0', '\u{85}', '\u{2028}', '\u{2029}'])
    {
        return Err("仅支持单行，内容未更改");
    }
    if retained.saturating_add(value.len()) > 262_144 || value.chars().count() > 65_536 {
        return Err("输入过长，内容未更改");
    }
    Ok(value)
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.colors;
        let this = cx.entity();
        let multi = self.memo.is_some();
        row()
            .track_focus(&self.focus)
            .key_context("Editor")
            .cursor(CursorStyle::IBeam)
            .w_full()
            .when(self.placement == Placement::Form, |e| {
                e.h(px(if multi { memo::CANVAS + 14. } else { 34. }))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(t.edge)
                    .bg(t.bg)
                    .px(px(10.))
                    .focus(move |s| s.border_color(t.accent))
            })
            .when(self.placement != Placement::Form, |e| e.h(px(28.)))
            .on_key_down(cx.listener(Self::keyboard))
            .when(multi, |e| {
                e.on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, _, cx| {
                    if let Some(memo) = &mut this.memo
                        && memo.wheel(e.delta.pixel_delta(px(33.)).y)
                    {
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    this.open_menu(Some(e.position), w, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.focus(window, cx, e.click_count >= 2);
                    if e.click_count == 1 {
                        this.point_to(e.position, e.modifiers.shift);
                        this.selecting = true;
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.selecting && e.pressed_button == Some(MouseButton::Left) {
                    this.point_to(e.position, true);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.selecting = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.selecting = false),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        this.update(cx, |field, cx| field.paint(bounds, window, cx))
                    },
                )
                .h(px(if multi { memo::CANVAS } else { 21. }))
                .w_full(),
            )
            .when_some(self.rejected, |e, reason| {
                e.child(
                    div()
                        .absolute()
                        .right(px(3.))
                        .rounded(px(4.))
                        .px(px(7.))
                        .bg(t.bg)
                        .text_color(t.red)
                        .text_size(px(12.))
                        .child(reason),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::single_line;

    #[test]
    fn paste_preserves_spaces_but_never_splices_values() {
        assert_eq!(single_line(" hello \r\n", true, 0), Ok(" hello "));
        assert_eq!(single_line("甲\t乙\n", true, 0), Ok("甲\t乙"));
        for text in [
            "aa\r\nbb",
            "\r\n",
            "a\n\n",
            "a\0b",
            "AA\u{2028}BB",
            "a\u{85}b",
        ] {
            assert!(single_line(text, true, 0).is_err());
        }
        assert!(single_line("甲\n", false, 0).is_err());
        assert_eq!(single_line("", false, 0), Ok(""));
    }

    #[test]
    fn limit_rejects_entire_uncommitted_edit_instead_of_a_prefix() {
        assert!(single_line(&"a".repeat(65_537), true, 0).is_err());
        assert!(single_line("中", true, 262_143).is_err());
        assert_eq!(single_line("🗃", true, 262_140), Ok("🗃"));
    }
}
