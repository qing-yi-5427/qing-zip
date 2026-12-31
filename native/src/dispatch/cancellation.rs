//! A cancellation belongs to the whole ticket, including the gap between
//! creation and verification. The service can refuse it once recycling or
//! final publication of a repaired copy begins.
use super::{ArchiveListing, Control, Failure, Loaded, Output, jobs};
use std::sync::atomic::Ordering;

impl Control {
    pub fn cancelling(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub fn cancel(&self) -> Result<(), String> {
        self.cancel_with(jobs::cancel_operation)
    }

    pub(crate) fn cancel_with(
        &self,
        signal: impl FnOnce(u64) -> Result<(), String>,
    ) -> Result<(), String> {
        // Serialize the acknowledgement with attaching and detaching a job.
        // Never keep a rejected request as the UI's cancellation state.
        let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if self.cancelling() {
            return Ok(());
        }
        if *active != 0 {
            signal(*active)?;
        }
        self.cancel.store(true, Ordering::Release);
        Ok(())
    }

    pub(crate) fn attach(&self, id: u64, signal: impl FnOnce(u64) -> Result<(), String>) {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        *active = id;
        // A click while the service was starting must reach this job. Its
        // first progress snapshot may already be in a non-cancellable phase.
        if self.cancelling() && signal(id).is_err() {
            self.cancel.store(false, Ordering::Release);
        }
    }

    pub(crate) fn detach(&self, id: u64) {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if *active == id {
            *active = 0;
        }
    }

    pub(super) fn load_listing(
        &self,
        take: impl FnOnce() -> Result<ArchiveListing, String>,
    ) -> Result<Output, Box<Failure>> {
        if self.cancelling() {
            return Err(cancelled_listing());
        }
        let listing = take().map_err(|message| Box::new(Failure::from(message)))?;
        if self.cancelling() {
            return Err(cancelled_listing());
        }
        Ok(Output::Directory(Box::new(Loaded::new(listing))))
    }
}

fn cancelled_listing() -> Box<Failure> {
    Box::new(Failure {
        cancelled: true,
        ..Failure::from("已取消读取目录。".to_owned())
    })
}

/// Indexing and event delivery can outlive the engine operation. Check again
/// on the UI thread before opening or refreshing a tab. A write receipt must
/// still reach its owner, even if a late cancellation was requested.
pub fn discard_cancelled_listing(
    result: Result<Output, Box<Failure>>,
    cancelled: bool,
    release: impl FnOnce(Box<Loaded>),
) -> Result<Output, Box<Failure>> {
    match result {
        Ok(Output::Directory(data)) if cancelled => {
            release(data);
            Err(cancelled_listing())
        }
        other => other,
    }
}

#[cfg(test)]
mod tests;
