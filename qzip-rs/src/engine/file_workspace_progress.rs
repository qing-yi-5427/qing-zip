//! Progress for a single pass over a file, never a completion receipt.
use super::{JobControl, Progress, ProgressWork};
use std::borrow::Cow;

pub(super) const COPY: &str = "workspace-copy";
pub(super) const VERIFY: &str = "workspace-check";

pub(super) struct Item<'a> {
    pub index: usize,
    pub total: usize,
    pub name: Cow<'a, str>,
}

impl Item<'_> {
    pub fn start(&self, ctl: &JobControl, phase: &str) {
        self.report(ctl, phase, None);
    }

    pub fn advance(&self, ctl: &JobControl, writing: bool, done: u64, size: u64) {
        // The reader submits full 1 MiB chunks and a final remainder.
        if done != size && done % (4 * 1024 * 1024) != 0 {
            return;
        }
        self.report(ctl, if writing { COPY } else { VERIFY }, Some((done, size)));
    }

    fn report(&self, ctl: &JobControl, phase: &str, bytes: Option<(u64, u64)>) {
        // Optional progress must never block a copy or its post-commit verification.
        let Ok(mut state) = ctl.progress.try_lock() else {
            return;
        };
        let (bytes_done, bytes_total) = bytes.unzip();
        *state = Progress {
            phase: phase.to_owned(),
            message: self.name.to_string(),
            percent: bytes
                .map(|(done, total)| ((u128::from(done) * 100 / u128::from(total)).min(99)) as u8),
            work: Some(ProgressWork {
                items_done: self.index,
                items_total: if self.total > 1 { self.total } else { 0 },
                bytes_done,
                bytes_total,
            }),
            ..Default::default()
        };
    }
}

#[test]
fn bytes_only_measure_the_current_pass() {
    let ctl = JobControl::new();
    let file = Item {
        index: 2,
        total: 5,
        name: "copy.txt".into(),
    };
    let mib = 1024 * 1024;
    file.start(&ctl, COPY);
    file.advance(&ctl, true, 4 * mib, 8 * mib);
    let state = ctl.snapshot();
    assert_eq!(state.phase, COPY);
    assert_eq!(state.message, "copy.txt");
    assert_eq!(state.percent, Some(50));
    let work = state.work.unwrap();
    assert_eq!((work.items_done, work.items_total), (2, 5));
    file.start(&ctl, VERIFY);
    assert_eq!(ctl.snapshot().work.unwrap().bytes_done, None);
    file.advance(&ctl, false, 8 * mib, 8 * mib);
    let state = ctl.snapshot();
    assert_eq!(state.phase, VERIFY);
    assert_eq!(state.percent, Some(99));
    assert_eq!(state.work.unwrap().items_done, 2);
}
