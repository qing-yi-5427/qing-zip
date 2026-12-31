use std::{
    fs::File,
    os::windows::io::AsRawHandle,
    path::Path,
    sync::{
        atomic::{AtomicU32, Ordering},
        Condvar, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

use qzip_core::{
    engine::{pin_archive_for_listing, standalone_7z_source, JobControl},
    operations::Request,
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        FileBasicInfo, GetDriveTypeW, GetFileInformationByHandle, GetFileInformationByHandleEx,
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO,
    },
};

struct Prepared {
    path: String,
    revision: Revision,
    started: Instant,
    id: u64,
}

#[derive(PartialEq, Eq)]
struct Revision {
    volume: u32,
    file_index: (u32, u32),
    creation: i64,
    modified: i64,
    changed: i64,
    size: u64,
}

// A window can close before slow path validation has returned. The same
// lock protects invalidation and publication; never hold it for disk I/O.
struct Slot {
    generation: u64,
    pending: Option<Prepared>,
}

static PREPARED: Mutex<Slot> = Mutex::new(Slot {
    generation: 0,
    pending: None,
});
static CLAIMED: Condvar = Condvar::new();
const MAX_AGE: Duration = Duration::from_secs(10);
// Bound speculative ZIP metadata by directory bytes and entry count.
const MAX_ZIP_DIRECTORY_BYTES: u64 = 32 * 1024 * 1024;
const MAX_7Z_BYTES: u64 = 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 128_000;

// Only the explicitly enabled disposable launch trace keeps counters. Normal
// launches perform one uninitialized OnceLock check per listing decision.
#[derive(Default, serde::Serialize)]
pub struct ListingDiagnostics {
    prepared: AtomicU32,
    reused: AtomicU32,
    fallback: AtomicU32,
}

static DIAGNOSTICS: OnceLock<ListingDiagnostics> = OnceLock::new();

pub fn enable_listing_diagnostics() -> &'static ListingDiagnostics {
    DIAGNOSTICS.get_or_init(ListingDiagnostics::default)
}

fn count(counter: impl FnOnce(&ListingDiagnostics) -> &AtomicU32) {
    if let Some(counters) = DIAGNOSTICS.get() {
        counter(counters).fetch_add(1, Ordering::Relaxed);
    }
}

fn zip_within_limits(bytes: u64, entries: usize) -> bool {
    bytes <= MAX_ZIP_DIRECTORY_BYTES && entries <= MAX_ZIP_ENTRIES
}

fn fixed_local_path(path: &str) -> bool {
    // A mapped/network/device path must not delay creation of the main window.
    let bytes = path.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) || bytes.get(1..3) != Some(b":\\") {
        return false;
    }
    let root = [u16::from(bytes[0]), b':' as u16, b'\\' as u16, 0];
    const DRIVE_FIXED: u32 = 3;
    (unsafe { GetDriveTypeW(windows::core::PCWSTR(root.as_ptr())) }) == DRIVE_FIXED
}

fn revision(file: &File) -> Option<Revision> {
    let handle = HANDLE(file.as_raw_handle());
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let mut basic = FILE_BASIC_INFO::default();
    unsafe {
        GetFileInformationByHandle(handle, &mut info).ok()?;
        GetFileInformationByHandleEx(
            handle,
            FileBasicInfo,
            (&mut basic as *mut FILE_BASIC_INFO).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
        .ok()?;
    }
    if info.nNumberOfLinks != 1 || info.dwFileAttributes & (0x400 | 0x10 | 0x1000) != 0 {
        return None;
    }
    Some(Revision {
        volume: info.dwVolumeSerialNumber,
        file_index: (info.nFileIndexHigh, info.nFileIndexLow),
        creation: basic.CreationTime,
        modified: basic.LastWriteTime,
        changed: basic.ChangeTime,
        size: (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow),
    })
}

fn listing_request(path: String) -> Request {
    Request {
        operation: "list".into(),
        path,
        detect_header_encryption: true,
        ..Request::default()
    }
}

pub(crate) struct Startup(u64);

/// Capture this before resolving the first path. Closing invalidates pending
/// work even if it hasn't reached the archive engine yet.
pub(crate) fn begin() -> Startup {
    Startup(
        PREPARED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .generation,
    )
}

impl Startup {
    fn current(&self) -> bool {
        PREPARED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .generation
            == self.0
    }

    fn publish(self, prepared: Prepared) -> bool {
        let mut state = PREPARED.lock().unwrap_or_else(|e| e.into_inner());
        if state.generation != self.0 || prepared.started.elapsed() >= MAX_AGE {
            drop(state);
            crate::jobs::discard_prepared_listing(prepared.id);
            return false;
        }
        let previous = state.pending.replace(prepared);
        count(|c| &c.prepared);
        drop(state);
        if let Some(old) = previous {
            CLAIMED.notify_all();
            crate::jobs::discard_prepared_listing(old.id);
        }
        true
    }

    /// Called by the primary process during startup, before the workspace is shown.
    pub(crate) fn prepare(self, path: String) {
        let started = Instant::now();
        if !self.current() {
            return;
        }
        let Some(extension) = Path::new(&path)
            .extension()
            .and_then(|value| value.to_str())
        else {
            return;
        };
        let zip = extension.eq_ignore_ascii_case("zip");
        if !zip && !extension.eq_ignore_ascii_case("7z") {
            return;
        }
        if !fixed_local_path(&path) {
            return;
        }
        let Ok(file) = pin_archive_for_listing(Path::new(&path)) else {
            return;
        };
        let Some(expected) = revision(&file) else {
            return;
        };
        let standalone = if zip {
            crate::jobs::pinned_zip_directory(&file)
                .ok()
                .flatten()
                .is_some_and(|directory| zip_within_limits(directory.bytes, directory.entries))
        } else {
            expected.size <= MAX_7Z_BYTES && standalone_7z_source(&file).unwrap_or(false)
        };
        if !standalone || !self.current() || started.elapsed() >= MAX_AGE {
            return;
        }

        // Pin the directory chain and the same leaf throughout the speculative read.
        let Ok(id) = crate::jobs::start_controlled(
            listing_request(path.clone()),
            false,
            JobControl::new(),
            move |_| drop(file),
        ) else {
            return;
        };
        let prepared = Prepared {
            path,
            revision: expected,
            started,
            id,
        };
        if !self.publish(prepared) {
            return;
        }
        // An unused prepared listing must not retain an entry vector indefinitely.
        if std::thread::Builder::new()
            .name("startup-listing-expiry".into())
            .spawn(move || expire(id, MAX_AGE.saturating_sub(started.elapsed())))
            .is_err()
        {
            expire(id, Duration::ZERO);
        }
    }
}

fn expire(id: u64, age: Duration) {
    let state = PREPARED.lock().unwrap_or_else(|e| e.into_inner());
    let (mut state, _) = CLAIMED
        .wait_timeout_while(state, age, |state| {
            state
                .pending
                .as_ref()
                .is_some_and(|prepared| prepared.id == id)
        })
        .unwrap_or_else(|e| e.into_inner());
    let prepared = state.pending.take_if(|prepared| prepared.id == id);
    drop(state);
    if let Some(prepared) = prepared {
        crate::jobs::discard_prepared_listing(prepared.id);
    }
}

pub(crate) fn discard_unclaimed() {
    let mut state = PREPARED.lock().unwrap_or_else(|e| e.into_inner());
    state.generation = state.generation.wrapping_add(1);
    let prepared = state.pending.take();
    drop(state);
    CLAIMED.notify_all();
    if let Some(prepared) = prepared {
        crate::jobs::discard_prepared_listing(prepared.id);
    }
}

fn claim(path: &str) -> Option<u64> {
    claim_with_revision(path, || {
        pin_archive_for_listing(Path::new(path))
            .ok()
            .and_then(|file| revision(&file))
    })
}

fn claim_with_revision(path: &str, read: impl FnOnce() -> Option<Revision>) -> Option<u64> {
    let mut state = PREPARED.lock().unwrap_or_else(|e| e.into_inner());
    let prepared = state.pending.take_if(|prepared| prepared.path == path)?;
    let startup = Startup(state.generation);
    drop(state);
    CLAIMED.notify_all();
    // The expiry thread no longer owns this item. Reopening the leaf can
    // cross the deadline or race the last window closing, even on a local drive.
    if prepared.started.elapsed() < MAX_AGE
        && read().is_some_and(|revision| revision == prepared.revision)
        && startup.current()
        && prepared.started.elapsed() < MAX_AGE
    {
        return Some(prepared.id);
    }
    crate::jobs::discard_prepared_listing(prepared.id);
    None
}

pub fn start_queued_archive_listing(
    path: String,
    use_password_book: Option<bool>,
) -> Result<u64, String> {
    crate::password_book::require_explicit_selection(use_password_book)?;
    if let Some(id) = claim(&path) {
        if crate::jobs::operation_status(id).is_ok() {
            count(|c| &c.reused);
            return Ok(id);
        }
    }
    count(|c| &c.fallback);
    crate::jobs::start_desktop_operation(listing_request(path), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_metadata_limits_are_independent_and_inclusive() {
        let bytes = 32 * 1024 * 1024;
        assert!(zip_within_limits(bytes, 128_000));
        assert!(!zip_within_limits(bytes + 1, 1));
        assert!(!zip_within_limits(64, 128_001));
    }

    #[test]
    fn cold_listing_claims_only_the_same_revision_once() {
        let _registry = crate::jobs::test_registry_guard();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.zip");
        let mut empty_zip = [0; 22];
        empty_zip[..4].copy_from_slice(b"PK\x05\x06");
        std::fs::write(&path, empty_zip).unwrap();
        let path =
            crate::instance::canonical_archive_path(path.to_string_lossy().into_owned()).unwrap();

        begin().prepare(path.clone());
        assert_eq!(claim("C:\\unrelated.zip"), None);
        let id = claim(&path).expect("the first queued archive should claim its own listing");
        assert_eq!(claim(&path), None);
        wait_for_listing(id);
        crate::jobs::forget_operation(id).unwrap();

        begin().prepare(path.clone());
        let stale = PREPARED.lock().unwrap().pending.as_ref().unwrap().id;
        wait_for_listing(stale);
        let replaced = dir.path().join("old.zip");
        std::fs::rename(&path, replaced).unwrap();
        std::fs::write(&path, empty_zip).unwrap();
        assert_eq!(claim(&path), None);
        assert!(crate::jobs::operation_status(stale).is_err());

        let busy = File::options().write(true).open(&path).unwrap();
        begin().prepare(path.clone());
        assert!(PREPARED.lock().unwrap().pending.is_none());
        drop(busy);

        begin().prepare(path.clone());
        let unclaimed = PREPARED.lock().unwrap().pending.as_ref().unwrap().id;
        expire(unclaimed, Duration::ZERO);
        CLAIMED.notify_all();
        assert_eq!(claim(&path), None);
        assert!(crate::jobs::operation_status(unclaimed).is_err());
    }

    #[test]
    fn early_close_replacement_and_late_publication_release_unclaimed_listings() {
        let _registry = crate::jobs::test_registry_guard();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("startup.zip");
        let mut archive = [0; 22];
        archive[..4].copy_from_slice(b"PK\x05\x06");
        std::fs::write(&path, archive).unwrap();
        let path =
            crate::instance::canonical_archive_path(path.to_string_lossy().into_owned()).unwrap();

        let early = begin();
        discard_unclaimed();
        early.prepare(path.clone());
        assert!(PREPARED.lock().unwrap().pending.is_none());

        let current = || PREPARED.lock().unwrap().pending.as_ref().unwrap().id;
        begin().prepare(path.clone());
        let first = current();
        wait_for_listing(first);
        begin().prepare(path.clone());
        let second = current();
        wait_for_listing(second);
        assert_ne!(first, second);
        assert!(crate::jobs::operation_status(first).is_err());
        expire(first, Duration::ZERO);
        assert_eq!(current(), second);

        let stale = begin();
        let delayed = PREPARED.lock().unwrap().pending.take().unwrap();
        discard_unclaimed();
        begin().prepare(path.clone());
        let latest = current();
        wait_for_listing(latest);
        assert!(!stale.publish(delayed));
        assert!(crate::jobs::operation_status(second).is_err());
        assert_eq!(current(), latest);
        discard_unclaimed();
        assert!(crate::jobs::operation_status(latest).is_err());
        assert!(claim(&path).is_none());
    }

    #[test]
    fn late_publication_and_close_during_revision_check_cannot_reuse_work() {
        let _registry = crate::jobs::test_registry_guard();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("delayed.zip");
        let mut archive = [0; 22];
        archive[..4].copy_from_slice(b"PK\x05\x06");
        std::fs::write(&path, archive).unwrap();
        let path =
            crate::instance::canonical_archive_path(path.to_string_lossy().into_owned()).unwrap();

        begin().prepare(path.clone());
        let mut delayed = PREPARED.lock().unwrap().pending.take().unwrap();
        let expired = delayed.id;
        wait_for_listing(expired);
        delayed.started = Instant::now() - MAX_AGE;
        assert!(!begin().publish(delayed));
        assert!(crate::jobs::operation_status(expired).is_err());

        begin().prepare(path.clone());
        let claimed = PREPARED.lock().unwrap().pending.as_ref().unwrap().id;
        wait_for_listing(claimed);
        let mut checked = false;
        let result = claim_with_revision(&path, || {
            let observed = revision(&File::open(&path).unwrap()).unwrap();
            discard_unclaimed();
            checked = true;
            Some(observed)
        });
        assert!(checked);
        assert_eq!(result, None);
        assert!(crate::jobs::operation_status(claimed).is_err());
    }

    #[test]
    fn cold_zip_listing_accepts_large_payload_with_small_directory() {
        let _registry = crate::jobs::test_registry_guard();
        let scratch = tempfile::tempdir().unwrap();
        let payload = scratch.path().join("ordinary.bin");
        let payload_bytes = 33 * 1024 * 1024;
        File::create(&payload)
            .unwrap()
            .set_len(payload_bytes)
            .unwrap();
        let archive = scratch.path().join("ordinary.zip");
        let options = qzip_core::engine::EngineOptions {
            method: Some("store".into()),
            ..Default::default()
        };
        qzip_core::engine::create(
            archive.to_str().unwrap(),
            &[payload.to_str().unwrap().to_owned()],
            "zip",
            &options,
        )
        .unwrap();
        assert!(archive.metadata().unwrap().len() > payload_bytes);
        let path =
            crate::instance::canonical_archive_path(archive.to_str().unwrap().to_owned()).unwrap();

        begin().prepare(path.clone());
        let id =
            claim(&path).expect("a small directory should prefetch despite a large ZIP payload");
        wait_for_listing(id);
        crate::jobs::forget_operation(id).unwrap();
    }

    fn wait_for_listing(id: u64) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for startup listing"
            );
            let snapshot = crate::jobs::wait_operation(id, Some(true)).unwrap();
            assert!(snapshot.result.is_none());
            match snapshot.status.as_str() {
                "running" => continue,
                "complete" => break,
                _ => panic!("listing failed: {:?}", snapshot.error),
            }
        }
    }
}
