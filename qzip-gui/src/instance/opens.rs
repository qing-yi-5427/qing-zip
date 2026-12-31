//! Maintain first-seen order and the last sender of each distinct path.
//! The IPC receiver can acknowledge several secondary launches while the first
//! archive is still being prepared. A window wake-up is not a launch boundary.
use super::OPEN_LIMIT;
use std::{collections::HashMap, sync::Mutex};

#[derive(Clone, Copy)]
pub(super) enum Origin {
    Startup,
    Forwarded,
}

#[derive(Default)]
struct Inbox {
    // Turn zero belongs to startup. Numbers restart after an atomic drain.
    queued: Vec<(String, u64)>,
    last: u64,
}

impl Inbox {
    fn turn(&mut self, origin: Origin) -> u64 {
        match origin {
            Origin::Startup => 0,
            Origin::Forwarded => {
                self.last += 1;
                self.last
            }
        }
    }

    fn admit(&mut self, files: Vec<String>, origin: Origin) -> bool {
        if files.is_empty() {
            return true;
        }
        if self.queued.is_empty() && files.len() == 1 {
            let turn = self.turn(origin);
            self.queued
                .extend(files.into_iter().map(|path| (path, turn)));
            return true;
        }
        // Decide on the complete batch first. Even a repeated path must
        // retain its previous focus owner if a sibling cannot be admitted.
        let mut positions: HashMap<_, _> = self
            .queued
            .iter()
            .enumerate()
            .map(|(index, (name, _))| (name.as_str(), index))
            .collect();
        let mut slots = Vec::with_capacity(files.len());
        for file in &files {
            let next = positions.len();
            let index = *positions.entry(file.as_str()).or_insert(next);
            if index >= OPEN_LIMIT {
                return false;
            }
            slots.push(index);
        }
        drop(positions);
        let turn = self.turn(origin);
        for (name, index) in files.into_iter().zip(slots) {
            if let Some((_, sender)) = self.queued.get_mut(index) {
                *sender = turn;
            } else {
                self.queued.push((name, turn));
            }
        }
        true
    }
}

static PENDING: Mutex<Inbox> = Mutex::new(Inbox {
    queued: Vec::new(),
    last: 0,
});

pub(super) fn enqueue_from(paths: Vec<String>, origin: Origin) -> bool {
    PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .admit(paths, origin)
}

/// Drain in first-seen order, preserving the most recent launch of each path.
/// Zero is the initial request. Greater values are later batches in this drain.
pub fn take_pending_opens() -> Vec<(String, u64)> {
    std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner())).queued
}

pub fn take_pending_archives() -> Vec<String> {
    take_pending_opens()
        .into_iter()
        .map(|(path, _)| path)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_batches_promote_repeats_without_reordering_or_consuming_slots() {
        let mut inbox = Inbox::default();
        assert!(inbox.admit(vec!["A".into(), "B".into()], Origin::Startup));
        assert!(inbox.admit(vec!["C".into(), "C".into()], Origin::Forwarded));
        assert!(inbox.admit(vec!["B".into(), "D".into()], Origin::Forwarded));
        assert!(inbox.admit(vec![], Origin::Forwarded));
        assert_eq!(
            inbox.queued,
            [
                ("A".into(), 0),
                ("B".into(), 2),
                ("C".into(), 1),
                ("D".into(), 2)
            ]
        );
        assert_eq!(inbox.last, 2);
    }

    #[test]
    fn a_refused_group_cannot_promote_an_earlier_selection() {
        let mut inbox = Inbox::default();
        let all = (0..OPEN_LIMIT).map(|i| i.to_string()).collect();
        assert!(inbox.admit(all, Origin::Startup));
        assert!(!inbox.admit(vec!["0".into(), "overflow".into()], Origin::Forwarded));
        assert_eq!(inbox.last, 0);
        assert!(inbox.queued.iter().all(|(_, turn)| *turn == 0));
        assert!(inbox.admit(vec!["0".into()], Origin::Forwarded));
        assert_eq!(inbox.queued.len(), OPEN_LIMIT);
        assert_eq!(inbox.queued[0].1, 1);
    }
}
