//! Folder controls outlive a search, sort or selection change. File rows,
//! context menus and actions on a selection still require an exact Target.
use super::{Browser, Nav, Tab, Work};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) struct LocationTarget {
    tab: u64,
    listing: u64,
    stale: bool,
    directory: usize,
    history: usize,
}

impl LocationTarget {
    fn at(tab: u64, listing: u64, stale: bool, b: &Browser) -> Self {
        Self {
            tab,
            listing,
            stale,
            directory: b.directory_id(),
            history: b.history_index(),
        }
    }

    pub(in crate::app) fn current(self, work: &Work) -> bool {
        work.browsing()
            && work.form.is_none()
            && !work.drag.active()
            && work.tab().is_some_and(|tab| {
                !tab.viewport.request.restoring() && tab.location_target() == self
            })
    }
}

/// A fold or reveal can put a different directory in the same visible slot.
/// Retain its immutable ordinal without copying long paths every frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) struct TreeTarget {
    owner: LocationTarget,
    pub(in crate::app) row: usize,
    ordinal: usize,
    expanded: bool,
}

impl Tab {
    pub(in crate::app) fn location_target(&self) -> LocationTarget {
        LocationTarget::at(self.id, self.listing_epoch, self.stale, self.browser())
    }

    pub(in crate::app) fn tree_target(&self, row: usize) -> Option<TreeTarget> {
        TreeTarget::at(self.id, self.listing_epoch, self.stale, self.browser(), row)
    }
}

impl TreeTarget {
    pub(super) fn at(tab: u64, listing: u64, stale: bool, b: &Browser, row: usize) -> Option<Self> {
        Some(Self {
            owner: LocationTarget::at(tab, listing, stale, b),
            row,
            ordinal: b.tree_ordinal(row)?,
            expanded: b.tree_row(row)?.expanded,
        })
    }

    pub(in crate::app) fn current(self, work: &Work) -> bool {
        self.owner.current(work)
            && work.prefs.tree
            && work
                .tab()
                .is_some_and(|tab| tab.tree_target(self.row) == Some(self))
    }

    pub(in crate::app) fn navigation(self, work: &Work, toggle: bool) -> Option<Nav> {
        if !self.current(work) {
            return None;
        }
        let tab = work.tab()?;
        let node = tab.browser().tree_row(self.row)?;
        if toggle {
            (node.has_children && tab.viewport.request.accepts_tree_toggle())
                .then(|| Nav::Toggle(node.path.to_owned()))
        } else {
            Some(Nav::Folder(node.path.to_owned()))
        }
    }
}
