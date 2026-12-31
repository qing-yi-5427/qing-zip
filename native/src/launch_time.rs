//! Opt-in phase marks for disposable Windows profiles. No filenames, command
//! lines or settings are recorded. Write once after GPUI has exited.
use std::{
    io::Write,
    sync::{Mutex, OnceLock},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

struct Timeline {
    start: Instant,
    epoch_us: u128,
    listings: &'static qing_desktop::startup_listing::ListingDiagnostics,
    marks: Mutex<Vec<(&'static str, u64)>>,
}

static TRACE: OnceLock<Timeline> = OnceLock::new();

pub fn active() -> bool {
    TRACE.get().is_some()
}

pub fn begin() {
    if std::env::var_os("QING_ZIP_LAUNCH_TIMES").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }
    let _ = TRACE.set(Timeline {
        start: Instant::now(),
        epoch_us: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros(),
        listings: qing_desktop::startup_listing::enable_listing_diagnostics(),
        marks: Mutex::new(Vec::with_capacity(24)),
    });
}

#[inline]
pub fn mark(label: &'static str) {
    if let Some(t) = TRACE.get()
        && let Ok(mut marks) = t.marks.lock()
        && !marks.iter().any(|(key, _)| *key == label)
    {
        marks.push((label, t.start.elapsed().as_micros() as u64));
    }
}

pub fn finish() {
    let Some(t) = TRACE.get() else { return };
    let temp = std::env::temp_dir();
    let Some(root) = temp.parent() else { return };
    if !temp.is_absolute()
        || temp != root.join("temp")
        || !std::fs::read(root.join(".qing-bench")).is_ok_and(|s| s == b"isolated-v1")
    {
        return;
    }
    let Ok(marks) = t.marks.lock() else { return };
    let path = temp.join(format!("launch-{}.json", std::process::id()));
    if let Ok(bytes) = serde_json::to_vec(&serde_json::json!({
        "entry_unix_us":t.epoch_us, "marks_us": *marks, "listings": t.listings
    })) && let Ok(mut f) = std::fs::File::create_new(path)
    {
        let _ = f.write_all(&bytes).and_then(|()| f.sync_all());
    }
}
