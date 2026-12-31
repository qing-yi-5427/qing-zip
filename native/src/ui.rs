//! Presentation primitives shared by the main workspace and utility windows.
mod appearance;
pub(crate) use appearance::ToolTheme;
pub use appearance::publish_appearance;
mod assets;
mod contrast;
mod extraction_rows;
mod observer;
pub use extraction_rows::ExtractionRows;
pub use observer::observe_system;
mod scroll;
mod window;
pub use scroll::{ScrollArea, reveal_row, scrollbar};
pub use window::{fit_client, hide_window, present, restore};
pub mod accessibility;
pub mod activity;
pub mod clipboard;
mod input;
pub mod messages;
pub mod vault;
use crate::preferences::Scheme;
pub use assets::{Assets, brand, file_icon, icon};
use gpui::{prelude::*, *};
pub use input::{Field, FieldEvent, display_path};

// DirectWrite's weight/stretch/style lookup can miss "Segoe UI Variable"
// even on Windows 11, causing a full font rescan on the first title bar.
pub const BRAND_FONT: &str = "Segoe UI";

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub scheme: Scheme,
    pub high_contrast: bool,
    pub on_fill: Hsla,
    pub dark: bool,
    pub bg: Hsla,
    pub rail: Hsla,
    pub surface: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    pub line: Hsla,
    pub edge: Hsla,
    pub ink: Hsla,
    pub secondary: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub fill: Hsla,
    pub fill_hover: Hsla,
    pub tint: Hsla,
    pub selection: Hsla,
    pub red: Hsla,
    pub green: Hsla,
    pub gold: Hsla,
    pub shadow: Hsla,
}

impl Palette {
    pub fn resolve(scheme: Scheme, appearance: WindowAppearance) -> Self {
        if let Some(palette) = contrast::current(scheme) {
            return palette;
        }
        let dark = match scheme {
            Scheme::System => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            Scheme::Dark => true,
            Scheme::Light => false,
        };
        Self::standard(scheme, dark)
    }

    fn standard(scheme: Scheme, dark: bool) -> Self {
        let c = |light: u32, night: u32| Hsla::from(rgb(if dark { night } else { light }));
        Self {
            scheme,
            high_contrast: false,
            on_fill: white(),
            dark,
            bg: c(0xffffff, 0x1c1e23),
            rail: c(0xf4f6fa, 0x17191e),
            surface: c(0xf8f9fb, 0x25282f),
            hover: c(0xebeef4, 0x2c3039),
            pressed: c(0xe2e6ef, 0x373c47),
            line: c(0xe8ebf1, 0x30343c),
            edge: c(0xd8dce5, 0x414650),
            ink: c(0x1c2433, 0xf1f3f7),
            secondary: c(0x475265, 0xc1c7d2),
            muted: c(0x5a677c, 0xa6b1c3),
            accent: c(0x265ed7, 0x91b5ff),
            fill: c(0x2863da, 0x2f62cd),
            fill_hover: c(0x2056c9, 0x396fdf),
            tint: c(0xe7efff, 0x233657),
            selection: c(0xdce9ff, 0x2a426d),
            red: c(0xb93243, 0xff9095),
            green: c(0x117457, 0x60d7ae),
            gold: c(0x975304, 0xf8bd65),
            shadow: rgba(if dark { 0x00000070 } else { 0x1c335624 }).into(),
        }
    }
    pub fn material(self, requested: &str) -> &str {
        if self.high_contrast {
            "solid"
        } else {
            requested
        }
    }

    pub fn row_height(self, compact: bool) -> f32 {
        if compact { 30. } else { 38. }
    }
}

/// Pair with a control's explicit KeyDown handler. GPUI also synthesizes
/// ClickEvent::Keyboard on KeyUp, even if the preceding KeyDown was consumed.
/// Filtering here leaves text editing, IME and other controls' key events alone.
pub fn pointer_click<V: 'static>(
    cx: &Context<V>,
    f: impl Fn(&mut V, &ClickEvent, &mut Window, &mut Context<V>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |view, event: &ClickEvent, window, cx| match event {
        ClickEvent::Mouse(_) => f(view, event, window, cx),
        ClickEvent::Keyboard(_) => {
            cx.stop_propagation();
            window.prevent_default();
        }
    })
}

/// Windows GPUI places the tooltip box one pixel from the pointer and
/// reverses the anchor at the bottom edge. Keep room for the cursor in
/// both directions. At the top, keep the entire tab strip readable.
pub struct Hint(pub SharedString, pub Palette);
impl Render for Hint {
    fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let width = (w.viewport_size().width - px(20.)).clamp(px(80.), px(510.));
        div()
            .pt((px(50.) - w.mouse_position().y).max(px(18.)))
            .pb(px(12.))
            .child(
                div()
                    .max_w(width)
                    .shadow_sm()
                    .rounded(px(6.))
                    .px(px(10.))
                    .py(px(5.))
                    .bg(self.1.ink)
                    .text_color(self.1.bg)
                    .font_family("Microsoft YaHei UI")
                    .text_size(px(12.))
                    .child(self.0.clone()),
            )
    }
}

pub fn row() -> Div {
    div().flex().flex_row().items_center().min_w_0()
}
pub fn col() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
pub fn space() -> Div {
    div().flex_1().min_w_0()
}
pub fn label(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_color(color)
        .child(text.into())
}
/// Section headings have no intrinsic width during a column's first
/// layout pass. A cached zero-width ellipsis would hide the whole title.
pub fn fixed_text(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_color(color)
        .child(text.into())
}
pub fn sub(text: impl Into<SharedString>, t: Palette) -> Div {
    fixed_text(text, t.muted)
        .text_size(px(12.))
        .line_height(px(18.))
}
pub fn title(text: impl Into<SharedString>, t: Palette) -> Div {
    fixed_text(text, t.ink)
        .text_size(px(20.))
        .line_height(px(30.))
        .font_weight(FontWeight::SEMIBOLD)
}
pub fn divider(t: Palette) -> Div {
    div().flex_none().h(px(1.)).w_full().bg(t.line)
}
pub fn vline(t: Palette) -> Div {
    div().flex_none().w(px(1.)).h(px(16.)).mx(px(5.)).bg(t.edge)
}
pub fn base(t: Palette) -> Div {
    col()
        .relative()
        .size_full()
        .overflow_hidden()
        .bg(t.bg)
        .text_color(t.ink)
        .font_family("Microsoft YaHei UI")
        .text_size(px(13.))
        .line_height(px(20.))
}

#[derive(Copy, Clone, Eq, PartialEq)]
pub enum Kind {
    Plain,
    Subtle,
    Active,
    Primary,
    Danger,
    ConfirmDelete,
}

/// Shared geometry for icon buttons and buttons with captions. Keep the
/// target wide enough for mouse and pen even with small line icons.
pub fn control(
    t: Palette,
    id: impl Into<ElementId>,
    symbol: &'static str,
    caption: impl Into<SharedString>,
    kind: Kind,
) -> Stateful<Div> {
    control_enabled(t, id, symbol, caption, kind, true)
}

pub fn control_enabled(
    t: Palette,
    id: impl Into<ElementId>,
    symbol: &'static str,
    caption: impl Into<SharedString>,
    kind: Kind,
    enabled: bool,
) -> Stateful<Div> {
    let caption = caption.into();
    let fg = match kind {
        _ if !enabled => t.muted,
        Kind::Active => t.accent,
        Kind::Primary | Kind::ConfirmDelete => t.on_fill,
        Kind::Danger => t.red,
        _ => t.ink,
    };
    let over = match kind {
        Kind::Primary => t.fill_hover,
        Kind::ConfirmDelete if t.high_contrast => t.fill_hover,
        Kind::ConfirmDelete => rgb(0xa32c3a).into(),
        Kind::Active => t.selection,
        _ => t.hover,
    };
    let filled = matches!(kind, Kind::Primary | Kind::ConfirmDelete);
    // Change only the surface on press. Dimming the label as well breaks
    // contrast for secondary text and for the system highlight palette.
    let pressed = match kind {
        Kind::Primary | Kind::ConfirmDelete if t.high_contrast => t.fill,
        Kind::Primary => rgb(if t.dark { 0x2554b6 } else { 0x1d4bb1 }).into(),
        Kind::ConfirmDelete => rgb(0x8c2432).into(),
        _ => t.pressed,
    };
    row()
        .id(id)
        .relative()
        .h(px(32.))
        .flex_none()
        .rounded(px(7.))
        .justify_center()
        .gap(px(6.))
        // Reserve the outline before press. Toggling border width on focus
        // would move the inset anchor used to position popups at high DPI.
        .border_1()
        .border_color(t.accent.opacity(0.))
        .when(enabled, |e| {
            e.focus(move |e| {
                if t.high_contrast {
                    // The Windows highlight can be identical to the foreground.
                    // Separate a solid outer ring from the fill without shifting
                    // layout, even on a control that already has a border.
                    e.border_color(if filled { t.on_fill } else { t.bg })
                        .shadow(vec![BoxShadow {
                            color: t.ink,
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(0.4),
                            spread_radius: px(1.8),
                        }])
                } else {
                    e.border_color(if filled { t.ink } else { t.accent })
                }
            })
        })
        .when(caption.is_empty(), |e| e.w(px(32.)))
        .when(!caption.is_empty(), |e| {
            let pad = if filled {
                13.
            } else if kind == Kind::Subtle {
                10.
            } else {
                9.
            };
            e.px(px(pad))
        })
        .when(kind == Kind::Primary, |e| e.bg(t.fill))
        .when(kind == Kind::Active, |e| e.bg(t.tint))
        .when(kind == Kind::Subtle, |e| {
            e.bg(t.surface).border_color(t.edge)
        })
        .when(kind == Kind::ConfirmDelete, |e| {
            e.bg(if t.high_contrast {
                t.fill
            } else {
                rgb(0xc33645).into()
            })
        })
        .when(!enabled && filled, |e| e.bg(t.hover))
        .when(t.high_contrast && kind == Kind::Active, |e| {
            e.border_color(t.accent)
        })
        .text_color(fg)
        .when(enabled, |e| {
            e.cursor_pointer()
                .hover(move |s| s.bg(over))
                .active(move |s| s.bg(pressed))
        })
        .when(!symbol.is_empty(), |e| e.child(icon(symbol, 16., fg)))
        .when(!caption.is_empty(), |e| {
            e.child(label(caption, fg).when(filled, |e| e.font_weight(FontWeight::SEMIBOLD)))
        })
}

pub fn checkbox(t: Palette, selected: bool) -> Div {
    row()
        .flex_none()
        .justify_center()
        .size(px(15.))
        .rounded(px(4.))
        .border_1()
        .bg(if selected { t.fill } else { t.bg })
        .border_color(if selected {
            t.fill
        } else if t.high_contrast {
            t.ink
        } else {
            t.muted.opacity(0.7)
        })
        .when(selected, |e| e.child(icon("check", 13., t.on_fill)))
}
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024. && i < UNITS.len() - 1 {
        v /= 1024.;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}
pub fn leaf(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
}
pub fn parent(path: &str) -> String {
    std::path::Path::new(path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}
pub fn caption(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                '�'
            } else {
                c
            }
        })
        .collect()
}
