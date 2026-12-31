//! Scroll state belongs to the projection that produced it. A search owns
//! a temporary viewport and never consumes the original scroll handle.
use super::*;
use std::cell::Cell;

#[derive(Default)]
pub(in crate::app) struct Viewport {
    grid: Cell<Option<Grid>>,
    origin: Option<Origin>,
    pub tree_cursor: Option<usize>,
    pub zooming: Option<u16>,
    pub request: navigation::Projection,
    pub(super) totals: Option<totals::Measure>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Grid {
    columns: usize,
    height: u16,
}

struct Origin {
    scroll: UniformListScrollHandle,
    horizontal: f32,
    grid: Option<Grid>,
}

// Reflow the first visible member, unless the keyboard cursor was visible.
// Do not jump to an offscreen selection after the user scrolls away from it.
fn anchor(old_columns: usize, top: f32, rows: f32, cursor: Option<usize>) -> (usize, bool) {
    if let Some(i) = cursor {
        let row = (i / old_columns) as f32;
        if row + 1. > top && row < top + rows {
            return (i, true);
        }
    }
    ((top.floor() as usize).saturating_mul(old_columns), false)
}

impl Viewport {
    fn reset_folder(
        &mut self,
        scroll: &mut UniformListScrollHandle,
        horizontal: f32,
        searching: bool,
    ) {
        // A folder jump (or refresh) and typing can be coalesced into one
        // projection. The new folder was never painted. Do not reuse either
        // the previous folder's viewport or the search results' scroll state.
        self.origin = searching.then(|| Origin {
            scroll: UniformListScrollHandle::new(),
            horizontal,
            grid: None,
        });
        *scroll = UniformListScrollHandle::new();
        self.grid.set(None);
    }
}

impl Tab {
    pub fn query(&self) -> &str {
        self.viewport
            .request
            .search
            .as_ref()
            .map_or_else(|| self.browser().query(), |(text, _)| text)
    }
    pub fn scope(&self) -> Scope {
        self.viewport
            .request
            .search
            .as_ref()
            .map_or_else(|| self.browser().scope(), |(_, scope)| *scope)
    }

    pub fn row_height(&self) -> f32 {
        self.viewport.grid.get().map_or_else(
            || {
                if self.icons {
                    self.icon_size as f32
                } else {
                    38.
                }
            },
            |grid| grid.height as f32,
        )
    }

    pub fn update_grid(&self, columns: usize, height: f32) {
        let current = Grid {
            columns,
            height: height.round() as u16,
        };
        let Some(previous) = self.viewport.grid.replace(Some(current)) else {
            return;
        };
        if previous == current {
            return;
        }
        let state = self.scroll.0.borrow();
        // GPUI records padded viewport size in last_item_size.item.
        // Grid height is the actual uniform row used in the previous frame.
        let row_height = f32::from(previous.height.max(1));
        let top = -f32::from(state.base_handle.offset().y) / row_height;
        let rows = f32::from(state.base_handle.bounds().size.height) / row_height;
        let (target, focused) = anchor(previous.columns, top, rows, self.browser().cursor());
        drop(state);
        let row = target.min(self.browser().len().saturating_sub(1)) / columns;
        self.scroll.scroll_to_item_strict(
            row,
            if focused {
                ScrollStrategy::Center
            } else {
                ScrollStrategy::Top
            },
        );
    }

    pub fn accept_projection(&mut self, next: Browser, width: f32, locate: bool) {
        let before = self.browser();
        let changed_folder = before.folder() != next.folder();
        let was_search = !before.query().is_empty();
        let is_search = !next.query().is_empty();
        let new_search =
            is_search && (before.query() != next.query() || before.scope() != next.scope());
        let reordered = (before.column(), before.descending(), before.flat())
            != (next.column(), next.descending(), next.flat());
        let mut reveal = reordered || changed_folder || locate;
        if changed_folder || locate {
            self.viewport
                .reset_folder(&mut self.scroll, self.horizontal.offset.get(), is_search);
            if let Some(i) = next.tree_position(next.folder()) {
                navigation::reveal_row(&self.tree_scroll, i, 30.);
            }
        } else if new_search {
            let scroll = std::mem::take(&mut self.scroll);
            let grid = self.viewport.grid.take();
            if !was_search {
                self.viewport.origin = Some(Origin {
                    scroll,
                    horizontal: self.horizontal.offset.get(),
                    grid,
                });
            }
            reveal = true;
        } else if was_search
            && !is_search
            && let Some(origin) = self.viewport.origin.take()
        {
            self.scroll = origin.scroll;
            self.horizontal.offset.set(origin.horizontal);
            self.viewport.grid.set(origin.grid);
            // A coalesced locate may have focused a child below the first page.
            reveal = origin.grid.is_none();
        }
        if reveal && let Some(i) = next.cursor() {
            navigation::reveal_row(&self.scroll, i / self.columns(width), self.row_height());
        }
        self.data.browser = next;
    }
}

#[cfg(test)]
mod tests {
    use super::{Grid, UniformListScrollHandle, Viewport, anchor};
    use std::rc::Rc;

    #[test]
    fn coalesced_folder_and_query_keep_the_two_lists_independent() {
        let mut viewport = Viewport::default();
        let mut scroll = UniformListScrollHandle::new();
        let previous = scroll.clone();
        viewport.grid.set(Some(Grid {
            columns: 5,
            height: 144,
        }));
        viewport.reset_folder(&mut scroll, 42., true);
        let origin = viewport.origin.as_ref().unwrap();
        assert_eq!(origin.horizontal, 42.);
        assert!(origin.grid.is_none() && viewport.grid.get().is_none());
        assert!(!Rc::ptr_eq(&origin.scroll.0, &previous.0));
        assert!(!Rc::ptr_eq(&origin.scroll.0, &scroll.0));
        assert!(!Rc::ptr_eq(&scroll.0, &previous.0));
        viewport.reset_folder(&mut scroll, 55., false);
        assert!(viewport.origin.is_none());
    }

    #[test]
    fn grid_reflow_preserves_visible_cursor_or_topmost_visible_item() {
        assert_eq!(anchor(8, 30.2, 5., Some(245)), (245, true));
        assert_eq!(anchor(8, 30.2, 5., Some(280)), (280, true));
        assert_eq!(anchor(8, 30.2, 5., Some(289)), (240, false));
        assert_eq!(anchor(8, 30.2, 5., Some(0)), (240, false));
        assert_eq!(anchor(8, 30.2, 5., None), (240, false));
        assert_eq!(anchor(1, 0., 6., Some(6)), (0, false));
        assert_eq!(anchor(1, 0., 6., Some(5)), (5, true));
    }
}
