//! A single transient field menu per application. The owner is weak, and
//! every callback is tied to the window and this exact menu invocation.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

use super::edit::Available;
use crate::ui::accessibility::Accessibility;

#[derive(Clone, Copy, Debug)]
pub(in crate::ui) struct Item {
    id: u64,
    command: Edit,
}

struct Open {
    id: u64,
    window: WindowId,
    owner: WeakEntity<Field>,
    position: Point<Pixels>,
    cursor: Option<Edit>,
    _blur: Subscription,
    _activation: Subscription,
}
impl Global for Open {}

impl Edit {
    fn entries(private: bool) -> &'static [Edit] {
        if private {
            &[Self::Paste, Self::Delete, Self::All]
        } else {
            &[
                Self::Undo,
                Self::Redo,
                Self::Cut,
                Self::Copy,
                Self::Paste,
                Self::Delete,
                Self::All,
            ]
        }
    }
    fn display(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Undo => ("撤销", "undo", "Ctrl+Z"),
            Self::Redo => ("重做", "redo", "Ctrl+Y"),
            Self::Cut => ("剪切", "cut", "Ctrl+X"),
            Self::Copy => ("复制", "copy", "Ctrl+C"),
            Self::Paste => ("粘贴", "paste", "Ctrl+V"),
            Self::Delete => ("删除", "trash", "Del"),
            Self::All => ("全选", "select-all", "Ctrl+A"),
        }
    }
}

fn navigate(available: Available, cursor: Option<Edit>, key: &str) -> Edit {
    let commands = Edit::entries(available.private);
    let reverse = matches!(key, "up" | "end");
    let start = cursor.and_then(|cmd| commands.iter().position(|c| *c == cmd));
    let count = commands.len();
    let start = match key {
        "home" | "end" => None,
        _ => start,
    }
    .unwrap_or(if reverse { 0 } else { count - 1 });
    for step in 1..=count {
        let delta = if reverse { count - step } else { step };
        let command = commands[(start + delta) % count];
        if available.allows(command) {
            return command;
        }
    }
    Edit::Paste
}

fn current(w: &Window, cx: &App) -> Option<u64> {
    cx.try_global::<Open>()
        .filter(|menu| menu.window == w.window_handle().window_id())
        .map(|menu| menu.id)
}

fn dismiss(id: u64, cx: &mut App) {
    if cx.try_global::<Open>().is_some_and(|menu| menu.id == id) {
        cx.remove_global::<Open>();
    }
}

pub(in crate::ui) fn invoke(item: Item, w: &mut Window, cx: &mut App) {
    if current(w, cx) != Some(item.id) {
        return;
    }
    let menu = cx.remove_global::<Open>();
    let _ = menu.owner.update(cx, |field, cx| {
        if field.focused(w) {
            field.edit(item.command, w, cx);
        }
    });
    w.refresh();
}

impl Field {
    pub(super) fn dismiss_menu(cx: &mut Context<Self>) {
        if let Some(menu) = cx.try_global::<Open>()
            && menu.owner.entity_id() == cx.entity_id()
        {
            dismiss(menu.id, cx);
        }
    }

    fn caret_origin(&self) -> Point<Pixels> {
        let b = &self.buffer;
        if let Some(rect) = self
            .memo
            .as_ref()
            .and_then(|memo| memo.rect(b.head..b.head))
        {
            return point(rect.left(), rect.bottom());
        }
        if let Some((line, bounds)) = &self.last {
            let x =
                bounds.left() + line.x_for_index(b.displayed(b.head, self.masked)) - self.offset;
            return point(x.clamp(bounds.left(), bounds.right()), bounds.bottom());
        }
        point(px(12.), px(12.))
    }

    pub(super) fn open_menu(
        &mut self,
        at: Option<Point<Pixels>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composing() {
            return;
        }
        self.focus(w, cx, false);
        self.selecting = false;
        if let Some(position) = at {
            let index = self.position(position).0;
            let selection = self.buffer.range();
            if selection.is_empty() || !(selection.start..=selection.end).contains(&index) {
                self.point_to(position, false);
            }
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed) | (1 << 63);
        let menu = Open {
            id,
            window: w.window_handle().window_id(),
            owner: cx.weak_entity(),
            position: at.unwrap_or_else(|| self.caret_origin()),
            cursor: at
                .is_none()
                .then(|| navigate(self.available(), None, "home")),
            _blur: cx.on_blur(&self.focus, w, move |_, _, cx| {
                dismiss(id, cx);
                cx.notify();
            }),
            _activation: cx.observe_window_activation(w, move |_, w, cx| {
                if !w.is_window_active() {
                    dismiss(id, cx);
                    cx.notify();
                }
            }),
        };
        cx.set_global(menu);
        w.refresh();
    }

    pub(super) fn menu_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &event.keystroke;
        let key = k.key.as_str();
        let m = k.modifiers;
        let toggle = !m.alt && !m.control && (key == "menu" || key == "f10" && m.shift);
        let Some(menu) = cx
            .try_global::<Open>()
            .filter(|menu| menu.owner.entity_id() == cx.entity_id())
        else {
            if toggle && !event.is_held {
                self.open_menu(None, w, cx);
            }
            return toggle;
        };
        let id = menu.id;
        let cursor = menu.cursor;
        match key {
            "up" | "down" | "home" | "end" => {
                cx.global_mut::<Open>().cursor = Some(navigate(self.available(), cursor, key));
            }
            "enter" | "space" if !event.is_held => {
                dismiss(id, cx);
                if let Some(edit) = cursor {
                    self.edit(edit, w, cx);
                }
            }
            "escape" | "tab" => dismiss(id, cx),
            _ if toggle && !event.is_held => dismiss(id, cx),
            _ if Edit::shortcut(key, m).is_some() => {
                dismiss(id, cx);
                return false;
            }
            _ => {}
        }
        true
    }
}

fn origin(at: f32, length: f32, viewport: f32) -> f32 {
    let start = if at + length + 6. <= viewport {
        at
    } else {
        at - length
    };
    start.clamp(6., (viewport - length - 6.).max(6.))
}

pub(in crate::ui) fn overlay<T: Clone + std::fmt::Debug + 'static>(
    ax: &Accessibility<T>,
    w: &Window,
    cx: &mut App,
) -> Option<Div> {
    let id = current(w, cx)?;
    let open = cx.global::<Open>();
    let Some(owner) = open.owner.upgrade() else {
        dismiss(id, cx);
        return None;
    };
    let field = owner.read(cx);
    if !field.focused(w) || field.composing() {
        dismiss(id, cx);
        return None;
    }
    let t = field.colors;
    let available = field.available();
    let commands = Edit::entries(available.private);
    let screen = w.viewport_size();
    let width = 207_f32.min((f32::from(screen.width) - 12.).max(1.));
    let dividers = if available.private { 1. } else { 2. };
    let space = 14. + dividers * 7.;
    let step = ((f32::from(screen.height) - 12. - space) / commands.len() as f32).clamp(18., 32.);
    let height = step * commands.len() as f32 + space;
    let x = origin(open.position.x.into(), width, screen.width.into());
    let y = origin(open.position.y.into(), height, screen.height.into());
    ax.scope(id);
    let mut surface = col()
        .id("field-menu")
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(width))
        .h(px(height))
        .bg(t.bg)
        .p(px(6.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.edge)
        .shadow_lg()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
    for (index, &command) in commands.iter().enumerate() {
        if matches!(command, Edit::Cut | Edit::All) {
            surface = surface.child(divider(t).my(px(3.)));
        }
        let (text, symbol, shortcut) = command.display();
        let enabled = available.allows(command);
        let selected = enabled && open.cursor == Some(command);
        let item = Item { command, id };
        let button = row()
            .id(("edit-command", index))
            .relative()
            .flex_none()
            .w_full()
            .h(px(step))
            .rounded(px(5.))
            .px(px(9.))
            .gap(px(9.))
            .when(selected, |el| el.bg(t.tint))
            .when(!enabled && !t.high_contrast, |el| el.opacity(0.53))
            .when(enabled, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.bg(t.hover))
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        invoke(item, w, cx);
                    })
            })
            .child(icon(symbol, 16., if enabled { t.ink } else { t.muted }))
            .child(label(text, if enabled { t.ink } else { t.muted }).flex_1())
            .child(sub(shortcut, t))
            .child(ax.edit_item(text, enabled.then_some(item), selected));
        surface = surface.child(button);
    }
    let cancel = move |_: &MouseDownEvent, w: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        dismiss(id, cx);
        w.refresh();
    };
    Some(
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Left, cancel)
            .on_mouse_down(MouseButton::Right, cancel)
            .on_mouse_down(MouseButton::Middle, cancel)
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(surface),
    )
}

#[cfg(test)]
mod tests {
    use super::{Available, Edit, navigate, origin};

    #[test]
    fn popup_flips_and_clamps_before_window_edges() {
        assert_eq!(origin(35., 205., 480.), 35.);
        assert_eq!(origin(477., 205., 480.), 269.);
        assert_eq!(origin(-2., 205., 480.), 6.);
        assert_eq!(origin(999., 205., 480.), 269.);
        assert_eq!(origin(100., 205., 180.), 6.);
    }

    #[test]
    fn keyboard_skips_disabled_and_unavailable_commands() {
        let empty = Available::default();
        for key in ["up", "down", "home", "end"] {
            assert_eq!(navigate(empty, Some(Edit::Paste), key), Edit::Paste);
        }
        assert_eq!(Edit::entries(true), [Edit::Paste, Edit::Delete, Edit::All]);
    }
}
