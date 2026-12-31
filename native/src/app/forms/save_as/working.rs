//! A live working file can change independently of the opened archive. Capture
//! the current version after choosing the row, without blocking the editor
//! while the user considers the name. Check it again under the final pin.
use desktop::nested;
use qzip_core::engine::{JobControl, listing_revision, pin_archive_for_listing};
use qing_desktop as desktop;
use std::path::Path;

const STALE: &str = "工作副本已变化，未另存。请返回后重新选择。";

fn reviewed<T>(
    id: u64,
    path: &str,
    action: impl FnOnce(String) -> Result<T, String>,
) -> Result<T, String> {
    let pin = pin_archive_for_listing(Path::new(path))?;
    if !nested::nested_sessions()?
        .iter()
        .any(|s| s.id == id && s.path == path)
    {
        return Err("编辑会话已结束。".into());
    }
    let revision = listing_revision(&pin, &JobControl::new())?;
    let output = action(revision);
    drop(pin);
    output
}

pub(super) fn revision(id: u64, path: &str) -> Result<String, String> {
    reviewed(id, path, Ok)
}

pub(super) fn publish(
    id: u64,
    path: String,
    expected: &str,
    dest: String,
) -> Result<String, String> {
    reviewed(id, &path, |revision| {
        if revision != expected {
            return Err(STALE.into());
        }
        desktop::desktop::copy_archive_file(path.clone(), dest)
    })
}
