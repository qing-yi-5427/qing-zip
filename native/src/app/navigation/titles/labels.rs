//! Chrome uses a one-line title on top and a second line for duplicate
//! names in the rail. Never change the accessibility label or window title.
use super::Title;
use crate::app::file_label;
use gpui::{Pixels, SharedString, Window, px};
use std::cell::RefCell;

#[derive(Clone)]
pub(in crate::app) struct Parts {
    pub name: SharedString,
    pub detail: Option<SharedString>,
}

struct Entry {
    scale: f32,
    width: Pixels,
    parts: Parts,
}

#[derive(Default)]
pub(super) struct Measured {
    strip: RefCell<Option<Entry>>,
    rail: RefCell<Option<Entry>>,
}

// Share surplus space without shrinking the compact layout. Bucket the
// allowance so a resize doesn't reshape every title for every pixel.
// Short labels keep their natural width, independent of the active tab.
fn strip_limit(room: f32, count: usize, duplicate: bool) -> f32 {
    let minimum = if duplicate { 255. } else { 205. };
    let spare = room / count.max(1) as f32 - 4. - minimum;
    minimum + 24. * (spare / 24.).floor().clamp(0., 4.)
}

impl Title {
    pub(in crate::app) fn strip(&self, w: &Window, room: f32, count: usize) -> (Parts, Pixels) {
        // Reserve controls, padding and outline (53), gaps (7 each)
        // and two pixels of slack for fractional DPI rounding.
        let duplicate = self.detail.is_some();
        let limit = strip_limit(room, count, duplicate);
        let width = limit - 53. - if duplicate { 21. } else { 14. };
        (self.parts(w, px(width - 2.), false), px(limit))
    }

    pub(in crate::app) fn rail(&self, w: &Window, rail: f32) -> Parts {
        // Side padding and edge (21), button (20), icon and gap (22).
        self.parts(w, px(rail - 65.), true)
    }

    fn parts(&self, w: &Window, width: Pixels, rail: bool) -> Parts {
        let cell = if rail {
            &self.measured.rail
        } else {
            &self.measured.strip
        };
        let mut cached = cell.borrow_mut();
        let scale = w.scale_factor();
        if let Some(entry) = cached.as_ref()
            && entry.scale == scale
            && entry.width == width
        {
            return entry.parts.clone();
        }
        let name_width = match self.detail.as_ref().filter(|_| !rail) {
            Some(parent) => {
                let detail = file_label::measure(format!("·  {parent}").into(), 12., w);
                (width - detail).clamp(px(80.), width - px(43.))
            }
            None => width,
        };
        let name = file_label::display_name(&self.base, name_width, w);
        let detail = self.detail.as_ref().map(|parent| {
            let (available, prefix) = if rail {
                (width, "")
            } else {
                (width - file_label::measure(name.clone(), 13., w), "·  ")
            };
            let text = format!("{prefix}{parent}");
            if file_label::measure(text.clone().into(), 12., w) <= available {
                return text.into();
            }
            // The first component distinguishes parents with a shared
            // trailing path. Prefer it over the common directory names.
            let head = parent.split(['\\', '/']).next().unwrap_or(parent);
            let short = format!("{prefix}{head}");
            file_label::small_label(&short, available, w)
        });
        let parts = Parts { name, detail };
        *cached = Some(Entry {
            scale,
            width,
            parts: parts.clone(),
        });
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::strip_limit;

    #[test]
    fn sparse_tabs_share_surplus_space_without_filling_the_drag_region() {
        assert_eq!(strip_limit(650., 1, false), 301.);
        assert_eq!(strip_limit(650., 2, false), 301.);
        assert_eq!(strip_limit(650., 2, true), 303.);
        for duplicate in [true, false] {
            for n in 1..=6 {
                let minimum = if duplicate { 255. } else { 205. };
                for w in [240., 544., 650., 1080., 1500., 2160.] {
                    let limit = strip_limit(w, n, duplicate);
                    assert!(limit == minimum || (limit + 4.) * n as f32 <= w);
                }
            }
        }
    }

    #[test]
    fn busy_strips_keep_the_compact_layout_and_small_resizes_reuse_labels() {
        assert_eq!(strip_limit(650., 3, false), 205.);
        assert_eq!(strip_limit(650., 16, true), 255.);
        assert_eq!(strip_limit(-12., 1, false), 205.);
        assert_eq!(strip_limit(470., 2, false), strip_limit(480., 2, false));
    }
}
