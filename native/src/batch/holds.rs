//! A recovery row is not a path-based authorization. Retain a check mark
//! across a refresh only for an unchanged, still eligible entry.
use qzip_core::engine::recovery_files::Folder;
use std::collections::{BTreeSet, HashSet};

const LIMIT: usize = 32; // qzip_core::engine::recovery_files::review
const STALE: &str = "恢复目录已变化或正在使用，请重新核对。";

pub struct RecoveryList {
    rows: Vec<Folder>,
    marked: BTreeSet<usize>,
}

pub type Selection = Vec<(String, String)>;

impl RecoveryList {
    pub fn new(rows: Vec<Folder>, previous: Selection) -> Self {
        let mut held = Self {
            rows,
            marked: BTreeSet::new(),
        };
        let mut ids = HashSet::new();
        let mut duplicates = HashSet::new();
        for item in &held.rows {
            if !ids.insert(item.id.clone()) {
                duplicates.insert(item.id.clone());
            }
        }
        let mut previous: HashSet<_> = previous.into_iter().take(LIMIT).collect();
        for (i, item) in held.rows.iter_mut().enumerate() {
            item.can_recycle &= item.complete
                && !item.busy
                && item.session.is_none()
                && !item.id.is_empty()
                && !item.revision.is_empty()
                && !duplicates.contains(&item.id);
            if item.can_recycle
                && !previous.is_empty()
                && previous.remove(&(item.id.clone(), item.revision.clone()))
            {
                held.marked.insert(i);
            }
        }
        held
    }

    pub fn rows(&self) -> &[Folder] {
        &self.rows
    }
    pub fn checked(&self, index: usize) -> bool {
        self.marked.contains(&index)
    }

    pub fn toggle(&mut self, index: usize) -> Result<(), &'static str> {
        if !self.rows.get(index).is_some_and(|row| row.can_recycle) {
            return Err(STALE);
        }
        if !self.marked.remove(&index) {
            if self.marked.len() == LIMIT {
                return Err("每次最多可回收 32 个目录。");
            }
            self.marked.insert(index);
        }
        Ok(())
    }

    pub fn chosen(&self) -> impl ExactSizeIterator<Item = &Folder> {
        self.marked.iter().map(|&i| &self.rows[i])
    }

    pub fn selection(&self) -> Selection {
        self.chosen()
            .map(|item| (item.id.clone(), item.revision.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: usize) -> Folder {
        Folder {
            id: format!("deep-{n:032x}"),
            path: format!("dir-{n}"),
            bytes: 1,
            files: 1,
            modified_ms: 0,
            revision: "rev1".to_owned(),
            can_recycle: true,
            complete: true,
            session: None,
            busy: false,
        }
    }

    #[test]
    fn checking_a_row_does_not_grant_consent_after_refresh() {
        let mut original = RecoveryList::new((0..5).map(entry).collect(), vec![]);
        for i in 0..5 {
            original.toggle(i).unwrap();
        }
        let mut rows: Vec<_> = (0..5).map(entry).rev().collect();
        rows[0].session = Some(9);
        rows[1].busy = true;
        rows[2].revision = "rev2".to_owned();
        rows[3].complete = false;
        let mut current = RecoveryList::new(rows, original.selection());
        assert_eq!(current.selection(), vec![(entry(0).id, "rev1".into())]);
        assert!(current.checked(4));
        for i in [0, 1, 3, 9] {
            assert!(current.toggle(i).is_err());
        }
        current.toggle(2).unwrap();
        assert_eq!(current.chosen().len(), 2);
        current.toggle(2).unwrap();
        assert_eq!(current.chosen().len(), 1);
    }

    #[test]
    fn ambiguous_ids_and_excess_selections_never_enter_a_review() {
        let mut rows: Vec<_> = (0..35).map(entry).collect();
        rows.push(entry(34));
        let mut view = RecoveryList::new(rows, vec![]);
        for i in [34, 35] {
            assert!(view.toggle(i).is_err());
        }
        for i in 0..32 {
            view.toggle(i).unwrap();
        }
        assert!(view.toggle(32).is_err());
        view.toggle(0).unwrap();
        view.toggle(32).unwrap();
        assert_eq!(view.selection().len(), 32);
    }
}
