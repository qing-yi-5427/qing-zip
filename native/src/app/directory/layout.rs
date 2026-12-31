//! One set of widths drives the header, rows, clipping and scroll thumb.
use super::*;
use std::cell::Cell;

const LEFT: f32 = 8. + 38.; // outer padding and selection box
const RIGHT: f32 = 8.;
const MIN_FITTED_NAME: f32 = 180.;
// The first drag freezes the fitted name in the manual column preferences.
// Use the same ceiling as qing_model::columns before the pointer moves.
const MAX_COLUMN_WIDTH: u16 = 800;

#[derive(Clone, Copy, Debug)]
pub(super) struct Resize {
    pub key: Column,
    pub start_x: f32,
    pub initial: u16,
    pub width: u16,
    pub fitted_name: Option<u16>,
}

impl Resize {
    pub fn at(mut self, x: f32) -> Self {
        let delta = x - self.start_x;
        self.width = if delta.abs() < 1. {
            self.initial
        } else {
            (self.initial as f32 + delta)
                .round()
                .clamp(64., MAX_COLUMN_WIDTH as f32) as u16
        };
        self
    }

    pub fn apply(self, columns: &mut [ColumnSpec]) {
        for spec in columns {
            if spec.id == self.key {
                spec.width = self.width;
            } else if spec.id == Column::Name
                && let Some(w) = self.fitted_name
            {
                spec.width = w.clamp(64, MAX_COLUMN_WIDTH);
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Width(Resize),
    Scroll { grab: f32 },
}

#[derive(Default)]
pub(in crate::app) struct ColumnView {
    pub offset: Cell<f32>,
    pub(super) drag: Cell<Option<Drag>>,
}

impl ColumnView {
    pub fn cancel(&self) -> bool {
        self.drag.take().is_some()
    }
    pub fn reset(&self) {
        self.cancel();
        self.offset.set(0.);
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Track {
    pub start: f32,
    pub width: f32,
    pub max: f32,
    pub offset: f32,
}

impl Track {
    pub fn thumb(self) -> f32 {
        (self.width * self.width / (self.width + self.max)).clamp(28., self.width.max(28.))
    }
    pub fn position(self) -> f32 {
        if self.max <= 0. {
            0.
        } else {
            self.offset / self.max * (self.width - self.thumb())
        }
    }
    pub fn scrolled(self, x: f32, grab: f32) -> f32 {
        let travel = (self.width - self.thumb()).max(1.);
        self.max * ((x - self.start - grab) / travel).clamp(0., 1.)
    }
}

pub(super) struct Layout {
    pub fields: Vec<ColumnSpec>,
    pub track: Track,
    pinned: bool,
}

impl Layout {
    pub fn new(columns: &Value, fit: bool, width: f32, state: &ColumnView) -> Self {
        let mut fields = qing_model::columns(columns);
        fields.retain(|c| c.visible);
        let available = (width - LEFT - RIGHT).max(1.);
        let live = match state.drag.get() {
            Some(Drag::Width(r)) if r.width != r.initial => Some(r),
            _ => None,
        };
        if let Some(resize) = live {
            resize.apply(&mut fields);
        } else if fit {
            // Hide trailing optional metadata first. Retain the user's order
            // and manual widths in preferences even on a narrow display.
            let mut other = fields
                .iter()
                .filter(|c| c.id != Column::Name)
                .map(|c| c.width as f32)
                .sum::<f32>();
            while other + MIN_FITTED_NAME > available {
                let Some(i) = fields
                    .iter()
                    .rposition(|c| !matches!(c.id, Column::Name | Column::Size))
                else {
                    break;
                };
                other -= fields.remove(i).width as f32;
            }
            let name = fields.iter_mut().find(|c| c.id == Column::Name).unwrap();
            name.width = (available - other)
                .clamp(MIN_FITTED_NAME, MAX_COLUMN_WIDTH as f32)
                .floor() as u16;
        }
        let total = fields.iter().map(|c| c.width as f32).sum::<f32>();
        let first = fields[0];
        // A large name column must not cover all the scrollable metadata.
        let pinned = first.id == Column::Name && available >= first.width as f32 + 112.;
        let fixed = if pinned { first.width as f32 } else { 0. };
        let max = (total - available).max(0.);
        let offset = state.offset.get().clamp(0., max);
        state.offset.set(offset);
        Self {
            fields,
            pinned,
            track: Track {
                start: LEFT + fixed,
                width: available - fixed,
                max,
                offset,
            },
        }
    }

    pub fn render<P: ParentElement, E: IntoElement>(
        &self,
        mut row_element: P,
        mut cell: impl FnMut(ColumnSpec) -> E,
    ) -> P {
        let mut fields = self.fields.iter().copied();
        if self.pinned {
            row_element = row_element.child(cell(fields.next().unwrap()));
        }
        let suffix = row()
            .relative()
            .left(px(-self.track.offset))
            .flex_none()
            .h_full()
            .w(px(self.track.width + self.track.max))
            .children(fields.map(cell));
        row_element.child(
            row()
                .h_full()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(suffix),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Column, ColumnView, Drag, Layout, Resize, Track, Value};

    #[test]
    fn fit_keeps_name_and_size_but_manual_layout_preserves_all_requested_widths() {
        let mut columns = qing_model::columns(&Value::Null);
        for column in &mut columns {
            column.visible = true;
        }
        let data = serde_json::to_value(&columns).unwrap();
        let state = ColumnView::default();
        let fitted = Layout::new(&data, true, 425., &state);
        assert_eq!(
            fitted.fields.iter().map(|s| s.id).collect::<Vec<_>>(),
            [Column::Name, Column::Size]
        );
        assert_eq!(fitted.track.max, 0.);
        let manual = Layout::new(&data, false, 425., &state);
        assert_eq!(manual.fields, columns);
        assert!(manual.track.max > 0.);
        assert!(!manual.pinned);
        state.offset.set(30_000.);
        let wide = Layout::new(&data, false, 890., &state);
        assert!(wide.pinned);
        assert_eq!(wide.track.offset, wide.track.max);
        assert_eq!(state.offset.get(), wide.track.max);
        assert_eq!(Layout::new(&data, false, 3100., &state).fields, columns);
        assert_eq!(state.offset.get(), 0.);
    }

    #[test]
    fn resize_respects_column_bounds_and_cancellation_restores_auto_fit() {
        let state = ColumnView::default();
        let standard = Layout::new(&Value::Null, true, 922., &state);
        let first = standard.fields[0].width;
        let resize = Resize {
            key: Column::Size,
            start_x: 401.,
            initial: 104,
            width: 104,
            fitted_name: Some(first),
        };
        assert_eq!(resize.at(401.1).width, 104);
        assert_eq!(resize.at(-100.).width, 64);
        assert_eq!(resize.at(1800.).width, 800);
        state.drag.set(Some(Drag::Width(resize.at(451.))));
        let live = Layout::new(&Value::Null, true, 922., &state);
        assert_eq!(live.fields[0].width, first);
        assert_eq!(live.fields[2].width, 154);
        assert_eq!(live.track.max, 50.);
        assert!(state.cancel());
        let restored = Layout::new(&Value::Null, true, 922., &state);
        assert_eq!(restored.fields, standard.fields);
        assert_eq!(restored.track.max, 0.);
    }

    #[test]
    fn first_drag_on_a_wide_table_changes_only_the_requested_column() {
        let state = ColumnView::default();
        let width = 2002.; // 3300 physical pixels at 150% with the sidebar
        let fitted = Layout::new(&Value::Null, true, width, &state);
        let name = fitted.fields[0].width;
        for (index, field) in fitted.fields.iter().enumerate() {
            let drag = Resize {
                key: field.id,
                start_x: 1000.,
                initial: field.width,
                width: field.width,
                fitted_name: Some(name),
            }
            .at(999.);
            let mut expected = fitted.fields.clone();
            expected[index].width -= 1;
            state.drag.set(Some(Drag::Width(drag)));
            let live = Layout::new(&Value::Null, true, width, &state);
            assert_eq!(live.fields, expected);
            assert_eq!(live.track.max, 0.);
            assert!(state.cancel());

            let mut saved = qing_model::columns(&Value::Null);
            drag.apply(&mut saved);
            let data = serde_json::to_value(saved).unwrap();
            let reopened = Layout::new(&data, false, width, &state);
            assert_eq!(reopened.fields, expected);
            assert_eq!(reopened.track.max, 0.);
        }
    }

    #[test]
    fn fit_reaches_the_saved_width_limit_without_replacing_manual_widths() {
        let state = ColumnView::default();
        let data = serde_json::json!([{"id": "name", "width": 98}]);
        for (width, expected) in [(260., 180), (1315.9, 799), (1316., 800), (3840., 800)] {
            let fitted = Layout::new(&data, true, width, &state);
            assert_eq!(fitted.fields[0].width, expected);
            assert_eq!(fitted.track.max > 0., width == 260.);
            let manual = Layout::new(&data, false, width, &state);
            assert_eq!(manual.fields[0].width, 98);
        }
    }

    #[test]
    fn horizontal_thumb_reaches_both_edges_with_any_grab_point() {
        let track = Track {
            start: 285.,
            width: 310.,
            max: 930.,
            offset: 405.,
        };
        for grab in [0., track.thumb() / 2., track.thumb()] {
            assert_eq!(track.scrolled(10., grab), 0.);
            assert_eq!(track.scrolled(6000., grab), track.max);
            assert!(
                (track.scrolled(track.start + track.position() + grab, grab) - track.offset).abs()
                    < 0.01
            );
        }
    }
}
