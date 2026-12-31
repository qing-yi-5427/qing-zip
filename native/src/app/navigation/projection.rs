//! Compose outstanding browser requests against the last published listing.
//! A newer search supersedes another search, not a folder change or refresh.
use super::{Browser, Column, Nav, Scope};

#[derive(Clone, Default)]
pub(in crate::app) struct Projection {
    pub search: Option<(String, Scope)>,
    sort: Option<(Column, bool)>,
    flat: Option<bool>,
    path: Option<Nav>,
    // Used only to recover preferences and the current folder. Row identity,
    // selection and entry data are always taken from the new revision.
    restore: Option<Browser>,
}

impl Nav {
    pub(in crate::app) fn available(&self, current: &Browser) -> bool {
        match self {
            Nav::Back => current.can_back(),
            Nav::Forward => current.can_forward(),
            Nav::Up => !current.folder().is_empty(),
            _ => true,
        }
    }
}

impl Projection {
    pub(super) fn restore(previous: Browser) -> Self {
        Self {
            restore: Some(previous),
            ..Self::default()
        }
    }

    pub(super) fn restoring(&self) -> bool {
        self.restore.is_some()
    }

    pub(super) fn previous<'a>(&'a self, current: &'a Browser) -> &'a Browser {
        self.restore.as_ref().unwrap_or(current)
    }

    pub fn order(&self, current: &Browser) -> (Column, bool) {
        let b = self.previous(current);
        self.sort.unwrap_or((b.column(), b.descending()))
    }

    pub fn flat(&self, current: &Browser) -> bool {
        self.flat.unwrap_or_else(|| self.previous(current).flat())
    }

    pub fn reset_order(&mut self) {
        self.sort = Some((Column::Name, false));
    }

    pub(super) fn changes_folder(&self) -> bool {
        self.restoring()
            || matches!(
                &self.path,
                Some(Nav::Back | Nav::Forward | Nav::Up | Nav::Folder(_) | Nav::Locate(_))
            )
    }

    pub(super) fn accepts_tree_toggle(&self) -> bool {
        self.path.is_none() && !self.restoring()
    }

    pub(super) fn record(&mut self, nav: Nav, current: &Browser, pending: bool) -> bool {
        if !nav.available(current) {
            return false;
        }
        match nav {
            Nav::Search(query, scope) => self.search = Some((query, scope)),
            Nav::Sort(column) => {
                let (before, desc) = self.order(current);
                self.sort = Some((column, before == column && !desc));
            }
            Nav::Flat => self.flat = Some(!self.flat(current)),
            Nav::Toggle(_) if !self.accepts_tree_toggle() => return false,
            Nav::Locate(_) | Nav::Mask(_, _) | Nav::SelectType(_, _) if pending => {
                return false;
            }
            Nav::Toggle(_) | Nav::Mask(_, _) | Nav::SelectType(_, _) => self.path = Some(nav),
            _ => {
                self.search = None;
                self.path = Some(nav);
            }
        }
        true
    }

    pub(super) fn apply(self, b: &mut Browser, current: impl Fn() -> bool) -> bool {
        if !current() {
            return false;
        }
        if let Some(mut previous) = self.restore {
            previous.refresh_from(b.clone());
            *b = previous;
        }
        // Resolve positions against the view where the action originated,
        // before a later sort or search has an opportunity to change them.
        if let Some(nav) = self.path {
            if !current() {
                return false;
            }
            match nav {
                Nav::Folder(p) => {
                    b.enter(&p);
                }
                Nav::Back => {
                    b.back();
                }
                Nav::Forward => {
                    b.forward();
                }
                Nav::Up => {
                    b.up();
                }
                Nav::Toggle(p) => {
                    b.toggle_tree(&p);
                }
                Nav::Locate(i) => {
                    b.locate(i);
                }
                Nav::Mask(mask, on) => b.select_mask(&mask, on),
                Nav::SelectType(i, on) => b.select_type(i, on),
                Nav::Sort(_) | Nav::Search(_, _) | Nav::Flat => unreachable!(),
            }
        }
        if let Some(flat) = self.flat {
            if !current() {
                return false;
            }
            b.set_flat(flat);
        }
        if let Some((column, descending)) = self.sort {
            if !current() {
                return false;
            }
            b.sort(column, descending);
        }
        match self.search {
            Some((query, scope)) => b.search_while(&query, scope, current),
            None => current(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qing_model::Entry;
    use std::sync::Arc;

    fn browser(items: &[&str]) -> Browser {
        Browser::new(Arc::new(
            items
                .iter()
                .map(|name| Entry {
                    name: (*name).to_owned(),
                    is_dir: false,
                    encrypted: false,
                    size: 1,
                    size_known: true,
                    packed_size: 1,
                    crc: String::new(),
                    method: String::new(),
                    modified: String::new(),
                    created: String::new(),
                    accessed: String::new(),
                    comment: String::new(),
                    attributes: String::new(),
                })
                .collect(),
        ))
    }

    #[test]
    fn unavailable_history_actions_cannot_clear_a_pending_search() {
        let mut b = browser(&["folder/member"]);
        let mut request = Projection::default();
        assert!(request.record(Nav::Search("member".into(), Scope::Archive), &b, false));
        for nav in [Nav::Back, Nav::Forward, Nav::Up] {
            assert!(!nav.available(&b));
            assert!(!request.record(nav, &b, true));
        }
        assert!(request.apply(&mut b, || true));
        assert_eq!(b.query(), "member");
        b.search("", Scope::Folder);
        assert!(b.enter("folder/"));
        assert!(Nav::Up.available(&b) && Nav::Back.available(&b));
        assert!(!Nav::Forward.available(&b));
        b.back();
        assert!(!Nav::Back.available(&b) && !Nav::Up.available(&b));
        assert!(Nav::Forward.available(&b));
    }

    #[test]
    fn folders_survive_search_but_not_slot_reuse_or_a_replaced_listing() {
        use super::super::TreeTarget;
        let mut b = browser(&["a/1/member", "a/2/member", "b/1/member", "b/2/member"]);
        let target = |b: &Browser, row| TreeTarget::at(9, 11, false, b, row);
        let slot = b.tree_position("a/1/").unwrap();
        let parent = b.tree_position("a/").unwrap();
        let before = target(&b, slot).unwrap();
        let branch = target(&b, parent).unwrap();
        b.search("member", Scope::Archive);
        b.select_all();
        b.sort(Column::Size, true);
        assert_eq!(Some(before), target(&b, slot));
        assert_ne!(Some(before), TreeTarget::at(8, 11, false, &b, slot));
        assert_ne!(Some(before), TreeTarget::at(9, 12, false, &b, slot));
        assert_ne!(Some(before), TreeTarget::at(9, 11, true, &b, slot));
        let mut elsewhere = b.clone();
        assert!(elsewhere.enter("b/"));
        assert_ne!(Some(before), target(&elsewhere, slot));
        assert!(b.toggle_tree("a/"));
        assert_eq!(b.tree_row(slot).unwrap().path, "b/");
        assert_ne!(Some(before), target(&b, slot));
        assert_ne!(Some(branch), target(&b, parent));
        assert_eq!(None, target(&b, b.tree_len()));
    }

    #[test]
    fn entering_a_folder_supersedes_pending_search_and_tree_folds_preserve_it() {
        let mut b = browser(&["a/1/item", "a/1/other", "b/1/readme"]);
        b.search("it", Scope::Archive);
        b.select_all();
        let mut next = Projection::default();
        assert!(next.record(Nav::Search("item".into(), Scope::Archive), &b, false));
        let mut folded = next.clone();
        assert!(folded.record(Nav::Toggle("a/".into()), &b, true));
        assert!(!folded.record(Nav::Toggle("b/".into()), &b, true));
        let mut reference = b.clone();
        assert!(folded.apply(&mut reference, || true));
        assert_eq!(reference.query(), "item");
        assert!(reference.tree_position("a/1/").is_none());

        assert!(next.record(Nav::Folder("b/1/".into()), &b, true));
        assert!(!next.record(Nav::Toggle("a/".into()), &b, true));
        assert!(next.apply(&mut b, || true));
        assert_eq!(b.query(), "");
        assert_eq!(b.folder(), "b/1/");
        assert_eq!(b.selection_len(), 0);
        assert_eq!(b.row(0).unwrap().name, "b/1/readme");
        assert!(b.back());
        assert_eq!(b.folder(), "");
        assert!(b.forward());
        assert_eq!(b.folder(), "b/1/");
        let mut restoring = Projection::restore(reference);
        assert!(!restoring.record(Nav::Toggle("a/".into()), &b, true));
    }

    #[test]
    fn a_late_query_keeps_the_destination_layout_and_latest_sort() {
        let mut b = browser(&["a/b/文件2", "a/c/文件10", "a/d/other", "else/文件3"]);
        let mut next = Projection::default();
        assert!(next.record(Nav::Folder("a/".into()), &b, false));
        assert!(next.record(Nav::Flat, &b, true));
        assert!(next.record(Nav::Search("文".into(), Scope::Archive), &b, true));
        assert!(next.record(Nav::Search("文件".into(), Scope::Folder), &b, true));
        assert!(next.record(Nav::Sort(Column::Name), &b, true));
        assert!(next.changes_folder());
        assert!(!next.clone().apply(&mut b, || false));
        assert_eq!(b.folder(), "");
        assert!(next.apply(&mut b, || true));
        assert_eq!(b.folder(), "a/");
        assert!(b.flat() && b.descending());
        assert_eq!(b.len(), 2);
        assert_eq!(b.row(0).unwrap().name, "a/c/文件10");
        b.search("", Scope::Folder);
        assert_eq!(b.len(), 6);
    }

    #[test]
    fn refresh_restores_preferences_but_never_old_rows_or_selection() {
        let mut old = browser(&["here/old", "here/nested/old"]);
        old.enter("here");
        old.set_flat(true);
        old.sort(Column::Size, true);
        old.select_all();
        let mut next = Projection::restore(old);
        let mut b = browser(&["here/nested/new", "else/new"]);
        assert!(next.flat(&b));
        assert_eq!(next.order(&b), (Column::Size, true));
        assert!(next.record(Nav::Search("new".into(), Scope::Folder), &b, true));
        assert!(!next.record(Nav::Locate(0), &b, true));
        assert!(next.apply(&mut b, || true));
        assert_eq!(b.folder(), "here/");
        assert_eq!(b.len(), 1);
        assert_eq!(b.row(0).unwrap().name, "here/nested/new");
        assert_eq!(b.selection_len(), 0);
        assert_eq!(b.cursor(), None);
    }

    #[test]
    fn repeated_commands_toggle_the_requested_view_and_discard_a_hidden_sort() {
        let mut b = browser(&["a/item", "b/item"]);
        let mut next = Projection::default();
        assert!(next.record(Nav::Flat, &b, false));
        assert!(next.record(Nav::Flat, &b, true));
        assert!(next.record(Nav::Sort(Column::Size), &b, true));
        assert!(next.record(Nav::Sort(Column::Size), &b, true));
        assert_eq!(next.order(&b), (Column::Size, true));
        next.reset_order();
        assert!(next.apply(&mut b, || true));
        assert_eq!(b.column(), Column::Name);
        assert!(!b.flat() && !b.descending());
    }

    #[test]
    fn type_selection_survives_a_later_sort_and_becomes_the_search_origin() {
        for select in [true, false] {
            let mut b = browser(&["a.txt", "b.bin", "c.TXT", "z.log"]);
            let at = b.position("a.txt").unwrap();
            b.select(at, false, false);
            if !select {
                b.select_all();
            }
            let previous = b.selected_names();
            let mut next = Projection::default();
            assert!(next.record(Nav::SelectType(at, select), &b, false));
            assert!(!next.record(Nav::SelectType(1, !select), &b, true));
            assert!(next.record(Nav::Sort(Column::Name), &b, true));
            assert!(next.record(Nav::Search("b".into(), Scope::Folder), &b, true));
            assert!(next.record(Nav::Search("c".into(), Scope::Folder), &b, true));
            assert!(!next.changes_folder());
            assert!(!next.clone().apply(&mut b, || false));
            assert_eq!(b.selected_names(), previous);
            assert!(next.apply(&mut b, || true));
            assert_eq!(b.query(), "c");
            assert_eq!(b.len(), 1);
            assert_eq!(b.selected(0), select);
            b.search("", Scope::Folder);
            assert!(b.descending());
            assert_eq!(
                b.selected_names(),
                if select {
                    ["c.TXT", "a.txt"]
                } else {
                    ["z.log", "b.bin"]
                }
            );
        }
    }

    #[test]
    fn locating_a_row_uses_the_order_before_a_later_sort() {
        let mut b = browser(&["a/selected10", "b/selected2"]);
        b.search("selected", Scope::Archive);
        let target = b.position("a/selected10").unwrap();
        let mut next = Projection::default();
        assert!(next.record(Nav::Locate(target), &b, false));
        assert!(next.record(Nav::Sort(Column::Name), &b, true));
        assert!(next.apply(&mut b, || true));
        assert_eq!(b.folder(), "a/");
        assert_eq!(b.selected_names(), ["a/selected10"]);
        assert_eq!(b.query(), "");
    }
}
