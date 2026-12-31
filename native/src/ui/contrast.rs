//! High contrast is a live Windows setting, independent of the user's saved
//! theme. Resolve expensive color operations on changes, never per row.
use super::{Palette, Scheme};
use gpui::{Hsla, Rgba, rgb};
use std::cell::Cell;
use windows::Win32::{
    Graphics::Gdi::{
        COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT,
        GetSysColor,
    },
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
    },
};

thread_local! {
    static THEME: Cell<Option<Option<Palette>>> = const {Cell::new(None)};
    static LIVE_READS: Cell<bool> = const {Cell::new(false)};
}

// Only isolated Debug tests opt into this sequence. The real WM_SYSCOLORCHANGE
// callback must invalidate a populated cache and wake the actual HWND.
#[cfg(debug_assertions)]
thread_local! {
    static FIXTURE_STEP: Cell<u8> = const {Cell::new(0)};
}

#[cfg(debug_assertions)]
pub(super) fn advance_fixture() {
    let _ = FIXTURE_STEP.try_with(|step| step.set(step.get().saturating_add(1)));
}

pub(super) fn uncached() {
    LIVE_READS.with(|enabled| enabled.set(true));
    invalidate();
}

pub(super) fn invalidate() {
    let _ = THEME.try_with(|c| c.set(None));
}

pub(super) fn current(scheme: Scheme) -> Option<Palette> {
    THEME.with(|cell| {
        let mut palette = cell.get().unwrap_or_else(|| {
            let value = system().map(Colors::palette);
            if !LIVE_READS.with(Cell::get) {
                cell.set(Some(value));
            }
            value
        })?;
        palette.scheme = scheme;
        Some(palette)
    })
}

// GetSysColor returns a COLORREF (0x00BBGGRR), not an RGB hex literal.
fn rgb_value(bgr: u32) -> u32 {
    ((bgr & 0xff) << 16) | (bgr & 0xff00) | ((bgr >> 16) & 0xff)
}

fn system() -> Option<Colors> {
    #[cfg(debug_assertions)]
    if std::env::var("QING_ZIP_ISOLATED").as_deref() == Ok("1") {
        match std::env::var("QING_ZIP_TEST_CONTRAST").as_deref() {
            Ok("ink") => return Some(Colors::INK),
            Ok("paper") => return Some(Colors::PAPER),
            Ok("cycle") => {
                return FIXTURE_STEP.with(|step| match step.get() {
                    0 => Some(Colors::INK),
                    1 => Some(Colors::PAPER),
                    _ => None,
                });
            }
            _ => (),
        }
    }
    let mut settings = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // Only read local accessibility preferences and color values. No registry
    // writes, theme changes or broadcasts, including during isolated tests.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            settings.cbSize,
            Some(std::ptr::from_mut(&mut settings).cast()),
            Default::default(),
        )
        .ok()?;
        if (settings.dwFlags & HCF_HIGHCONTRASTON).0 == 0 {
            return None;
        }
        Some(Colors {
            paper: rgb_value(GetSysColor(COLOR_WINDOW)),
            ink: rgb_value(GetSysColor(COLOR_WINDOWTEXT)),
            mark: rgb_value(GetSysColor(COLOR_HIGHLIGHT)),
            label: rgb_value(GetSysColor(COLOR_HIGHLIGHTTEXT)),
            link: rgb_value(GetSysColor(COLOR_HOTLIGHT)),
        })
    }
}

#[derive(Clone, Copy)]
struct Colors {
    paper: u32,
    ink: u32,
    mark: u32,
    label: u32,
    link: u32,
}

fn luminance(c: Rgba) -> f32 {
    let linear = |n: f32| {
        if n <= 0.04045 {
            n / 12.92
        } else {
            ((n + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn readable(preferred: Rgba, against: Rgba) -> Rgba {
    if contrast(preferred, against) >= 4.5 {
        preferred
    } else if luminance(against) > 0.179 {
        rgb(0)
    } else {
        rgb(0xffffff)
    }
}

impl Colors {
    #[cfg(any(debug_assertions, test))]
    const INK: Self = Self {
        paper: 0,
        ink: 0xffffff,
        mark: 0xffe342,
        label: 0,
        link: 0x5df6ff,
    };
    #[cfg(any(debug_assertions, test))]
    const PAPER: Self = Self {
        paper: 0xffffff,
        ink: 0,
        mark: 0x2635a3,
        label: 0xffffff,
        link: 0x701ab6,
    };

    fn palette(self) -> Palette {
        let bg = rgb(self.paper);
        let fg = readable(rgb(self.ink), bg);
        let mut mark = rgb(self.mark);
        if contrast(mark, bg) < 3.0 {
            mark = fg;
        }
        let on_fill = readable(rgb(self.label), mark);
        // Lists render text, icons and metadata in multiple foregrounds.
        // Tint their background towards the selection, preserving readability
        // even when the Windows highlight is a luminous yellow.
        let shade = |density| {
            let c = bg.blend(Rgba { a: density, ..mark });
            if contrast(fg, c) >= 4.5 { c } else { bg }
        };
        let selection = shade(0.25);
        let accent = if [bg, selection, shade(0.13), shade(0.19)]
            .into_iter()
            .all(|c| contrast(rgb(self.link), c) >= 4.5)
        {
            rgb(self.link)
        } else {
            fg
        };
        let ink: Hsla = fg.into();
        Palette {
            scheme: Scheme::System,
            high_contrast: true,
            dark: luminance(bg) < luminance(fg),
            bg: bg.into(),
            rail: bg.into(),
            surface: bg.into(),
            hover: shade(0.13).into(),
            pressed: selection.into(),
            edge: ink,
            line: fg.into(),
            ink,
            secondary: ink,
            muted: ink,
            accent: accent.into(),
            fill: mark.into(),
            on_fill: on_fill.into(),
            fill_hover: mark.into(),
            tint: shade(0.19).into(),
            selection: selection.into(),
            red: ink,
            green: ink,
            gold: ink,
            shadow: ink.opacity(0.),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_bgr_and_both_contrast_polarities() {
        assert_eq!(rgb_value(0x1256fa), 0xfa5612);
        for colors in [Colors::INK, Colors::PAPER] {
            let t = colors.palette();
            assert!(t.high_contrast);
            assert_eq!(t.dark, colors.paper == 0);
            assert_eq!(t.ink, Hsla::from(rgb(colors.ink)));
            assert_eq!(t.fill, Hsla::from(rgb(colors.mark)));
            assert_eq!(t.on_fill, Hsla::from(rgb(colors.label)));
        }
    }

    #[test]
    fn ordinary_labels_remain_legible_on_pressed_and_selected_surfaces() {
        for (scheme, dark) in [(Scheme::Light, false), (Scheme::Dark, true)] {
            let t = Palette::standard(scheme, dark);
            for bg in [
                t.bg,
                t.rail,
                t.surface,
                t.hover,
                t.pressed,
                t.tint,
                t.selection,
            ] {
                for fg in [
                    t.ink,
                    t.secondary,
                    t.muted,
                    t.accent,
                    t.green,
                    t.red,
                    t.gold,
                ] {
                    let ratio = contrast(bg.into(), fg.into());
                    assert!(ratio >= 4.5, "{ratio:.2} with {bg:?} and {fg:?}");
                }
            }
            for fill in [t.fill, t.fill_hover] {
                assert!(contrast(t.on_fill.into(), fill.into()) >= 4.5);
            }
        }
    }

    #[test]
    fn text_and_active_states_have_readable_fallbacks() {
        for colors in [
            Colors::INK,
            Colors::PAPER,
            Colors {
                paper: 0x1c2334,
                ink: 0xebebeb,
                mark: 0x48c86b,
                label: 0x44b443,
                link: 0x282848,
            },
            Colors {
                paper: 0xd9d0b6,
                ink: 0xebe3dc,
                mark: 0xb0b0ab,
                label: 0xffffff,
                link: 0xfa0011,
            },
        ] {
            let t = colors.palette();
            for bg in [
                t.bg,
                t.rail,
                t.hover,
                t.pressed,
                t.tint,
                t.selection,
                t.surface,
            ] {
                for fg in [t.ink, t.accent, t.muted, t.red, t.green, t.secondary] {
                    assert!(contrast(bg.into(), fg.into()) >= 4.49, "{bg:?} {fg:?}");
                }
            }
            assert!(contrast(t.fill.into(), t.bg.into()) >= 2.99);
            assert!(contrast(t.fill.into(), t.on_fill.into()) >= 4.49);
            assert_eq!(t.material("mica"), "solid");
        }
    }
}
