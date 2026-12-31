//! A batch owns the cache mutex while reading. Hits remain reusable, but a
//! failed decode, policy review or cancellation must not leave new plaintext
//! for the next request. Keep only the names to undo, never a second cache.
use super::{ArchiveCache, Identity, CACHE_ENTRIES, CACHE_LIMIT, MINIMIZED_CACHE_LIMIT};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub(super) fn current(epoch: u64, live: &AtomicU64, stopped: &AtomicBool) -> Result<(), String> {
    if live.load(Ordering::SeqCst) == epoch && !stopped.load(Ordering::Acquire) {
        Ok(())
    } else {
        Err("预览已取消".to_owned())
    }
}

impl ArchiveCache {
    fn reserve(&mut self, bytes: usize, member_limit: usize, minimized: bool) -> bool {
        let limit = if minimized {
            MINIMIZED_CACHE_LIMIT
        } else {
            CACHE_LIMIT
        };
        if self.identity.volatile != 0 || bytes > member_limit.min(limit) {
            return false;
        }
        self.trim(limit - bytes, CACHE_ENTRIES - 1);
        true
    }

    pub(super) fn store(&mut self, name: &str, bytes: &[u8], member_limit: usize, minimized: bool) {
        if self.reserve(bytes.len(), member_limit, minimized) {
            self.raw_bytes += bytes.len();
            self.raw.push_back((name.into(), bytes.to_vec()));
        }
    }
}

pub(super) struct Request<'cache, 'name> {
    pub(super) cache: &'cache mut ArchiveCache,
    missing: Vec<&'name str>,
}

impl<'cache, 'name> Request<'cache, 'name> {
    pub(super) fn begin(
        slot: &'cache mut Option<ArchiveCache>,
        epoch: u64,
        identity: Identity,
        names: &[&'name str],
    ) -> Self {
        if slot
            .as_ref()
            .is_some_and(|c| c.epoch != epoch || c.identity != identity)
        {
            *slot = None;
        }
        let cache = slot.get_or_insert_with(|| ArchiveCache {
            epoch,
            identity,
            raw: VecDeque::new(),
            raw_bytes: 0,
        });
        let missing = names
            .iter()
            .copied()
            .filter(|&name| !cache.raw.iter().any(|(key, _)| key == name))
            .collect();
        Self { cache, missing }
    }

    pub(super) fn all_cached(&self) -> bool {
        self.missing.is_empty()
    }

    pub(super) fn finish<T>(
        mut self,
        output: T,
        current: impl Fn() -> Result<(), String>,
        policy: impl FnOnce() -> Result<(), String>,
    ) -> Result<T, String> {
        current()?;
        policy()?;
        // The final policy read can itself overlap a tab close or a stop.
        current()?;
        self.missing.clear();
        Ok(output)
    }
}

impl Drop for Request<'_, '_> {
    fn drop(&mut self) {
        if !self.missing.is_empty() {
            self.cache
                .raw
                .retain(|(name, _)| !self.missing.contains(&name.as_str()));
            self.cache.raw_bytes = self.cache.raw.iter().map(|(_, bytes)| bytes.len()).sum();
        }
    }
}

#[cfg(test)]
mod tests;
