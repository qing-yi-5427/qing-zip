//! Event-driven wait for a gap in application-wide job admission.
//! A notification never grants permission to remove a working copy.
use super::{has_running, registry};
use std::{
    collections::BTreeMap,
    future::poll_fn,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    task::{Poll, Waker},
};

static NEXT: AtomicU64 = AtomicU64::new(1);
static WAITING: Mutex<BTreeMap<u64, Waker>> = Mutex::new(BTreeMap::new());

struct Registration(u64);

impl Drop for Registration {
    fn drop(&mut self) {
        // Cancellation of a window-owned task must not leave a parked waker.
        let old = WAITING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
        drop(old);
    }
}

pub(crate) async fn wait_idle() -> Result<(), String> {
    let ticket = Registration(NEXT.fetch_add(1, Ordering::Relaxed));
    poll_fn(|cx| {
        let Ok(jobs) = registry().lock() else {
            return Poll::Ready(Err("任务状态不可用，工作副本已保留。".into()));
        };
        // Subscribe under the wait-list lock, which finish takes after
        // dropping job.state. A completion cannot be missed between the
        // running check and registration.
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        if !has_running(&jobs) {
            return Poll::Ready(Ok(()));
        }
        if jobs.values().any(|j| j.state.is_poisoned()) {
            return Poll::Ready(Err("任务状态不可用，工作副本已保留。".into()));
        }
        let old = waiting.insert(ticket.0, cx.waker().clone());
        drop(waiting);
        drop(jobs);
        drop(old);
        Poll::Pending
    })
    .await
}

pub(super) fn completed() {
    // Wake on completion for every window. A concurrent admission, or a
    // remaining active job, causes a fresh registration on the next poll.
    let requests = std::mem::take(&mut *WAITING.lock().unwrap_or_else(|e| e.into_inner()));
    for (_, waker) in requests {
        waker.wake();
    }
}
