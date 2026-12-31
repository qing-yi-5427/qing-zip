//! Text and files are separate clipboard formats. Keep a single, app-owned
//! selection on isolated desktops. Never fall back to the user's clipboard.
use crate::preferences::isolated;
use gpui::{App, Global};
use qing_desktop::desktop::{
    ClipboardSelection, ClipboardSequence, ClipboardText, CreatedFiles, LocalFiles, clipboard_paths,
};
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
};

/// Copy requests can overlap. A later explicit text or file copy supersedes
/// earlier pending work, including while it waits for staging admission.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Generation {
    serial: u64,
    sequence: Option<ClipboardSequence>,
}

#[derive(Default)]
struct Requests {
    latest: Generation,
    verification: Weak<AtomicBool>,
}
impl Global for Requests {}

impl Requests {
    fn advance(
        &mut self,
        sequence: Option<ClipboardSequence>,
        verification: Weak<AtomicBool>,
    ) -> Generation {
        if let Some(cancel) = self.verification.upgrade() {
            cancel.store(true, Ordering::Release);
        }
        self.verification = verification;
        self.latest = Generation {
            serial: self.latest.serial.wrapping_add(1),
            sequence,
        };
        self.latest
    }
}

fn next(
    sequence: Option<ClipboardSequence>,
    verification: Weak<AtomicBool>,
    cx: &mut App,
) -> Generation {
    cx.default_global::<Requests>()
        .advance(sequence, verification)
}

/// Capture both the app's request order and the state of the user's
/// clipboard. The isolated path never queries the system clipboard.
pub fn reserve(hwnd: isize, cx: &mut App) -> Result<Generation, String> {
    reserve_with_check(hwnd, Weak::new(), cx)
}

/// A newer app copy also stops any in-flight read of a large archive.
/// The form owns the cancellation flag. The clipboard never retains it.
pub fn reserve_with_check(
    hwnd: isize,
    verification: Weak<AtomicBool>,
    cx: &mut App,
) -> Result<Generation, String> {
    let sequence = if isolated() {
        None
    } else {
        Some(ClipboardSequence::capture(hwnd)?)
    };
    Ok(next(sequence, verification, cx))
}

const REPLACED: &str = "已有新的复制请求，本次复制已取消。";

impl Generation {
    pub fn current(self, cx: &App) -> bool {
        cx.try_global::<Requests>()
            .is_some_and(|r| r.latest == self)
    }

    pub fn prepare_text(self, text: String) -> Result<PreparedText, String> {
        let target = if self.sequence.is_some() {
            TextTarget::System(ClipboardText::new(&text)?)
        } else if text.contains('\0') {
            return Err("文本包含空字符，无法完整复制。".to_owned());
        } else {
            TextTarget::Local(text)
        };
        Ok(PreparedText {
            generation: self,
            target,
        })
    }

    /// false means another process holds the clipboard. A delay and
    /// fresh form/generation checks must precede any further attempt.
    pub fn try_publish_created(
        self,
        files: &CreatedFiles,
        hwnd: isize,
        cx: &mut App,
    ) -> Result<bool, String> {
        if !self.current(cx) {
            return Err(REPLACED.into());
        }
        match (self.sequence, isolated()) {
            (None, true) => replace(Private::Files(FileList::Created(files.snapshot())), cx),
            (Some(sequence), false) => {
                if !files.try_publish(hwnd, sequence)? {
                    return Ok(false);
                }
            }
            _ => return Err(REPLACED.into()),
        }
        next(None, Weak::new(), cx);
        Ok(true)
    }

    pub fn publish_files(
        self,
        files: Arc<ClipboardSelection>,
        hwnd: isize,
        cx: &mut App,
    ) -> Result<(), String> {
        if !self.current(cx) {
            return Err(REPLACED.into());
        }
        match (self.sequence, isolated()) {
            (None, true) => {
                files.require_verified()?;
                replace(Private::Files(FileList::Extracted(files)), cx);
            }
            (Some(sequence), false) => files.publish(hwnd, sequence)?,
            _ => return Err(REPLACED.into()),
        }
        next(None, Weak::new(), cx);
        Ok(())
    }
}

enum TextTarget {
    Local(String),
    System(ClipboardText),
}

pub struct PreparedText {
    generation: Generation,
    target: TextTarget,
}

impl PreparedText {
    pub fn publish(self, hwnd: isize, cx: &mut App) -> Result<(), String> {
        if !self.generation.current(cx) {
            return Err(REPLACED.into());
        }
        match (self.target, self.generation.sequence, isolated()) {
            (TextTarget::Local(text), None, true) => replace(Private::Text(text), cx),
            (TextTarget::System(text), Some(sequence), false) => text.publish(hwnd, sequence)?,
            _ => return Err(REPLACED.into()),
        }
        next(None, Weak::new(), cx);
        Ok(())
    }
}

#[derive(Clone)]
enum FileList {
    Extracted(Arc<ClipboardSelection>),
    Created(LocalFiles),
}

enum Private {
    Text(String),
    Files(FileList),
}
impl Global for Private {}

fn replace(value: Private, cx: &mut App) {
    if cx.try_global::<Private>().is_some() {
        let old = cx.remove_global::<Private>();
        // Dropping a file selection can reclaim the last private export.
        cx.background_executor()
            .spawn(async move { drop(old) })
            .detach();
    } else {
        // GPUI does not drain globals at shutdown. Release the last private
        // selection before process exit, after the event loop has stopped.
        // Real CF_HDROP offers belong to the shell and never enter this slot.
        cx.on_app_quit(|cx| {
            drop(cx.remove_global::<Private>());
            std::future::ready(())
        })
        .detach();
    }
    cx.set_global(value);
}

pub fn read_text(cx: &App) -> Option<String> {
    if !isolated() {
        return cx.read_from_clipboard().and_then(|clip| clip.text());
    }
    match cx.try_global::<Private>() {
        Some(Private::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

/// For short, already materialized text. Large selections and manifests
/// prepare their own offer on a background executor.
pub fn write_text(text: String, hwnd: isize, cx: &mut App) -> Result<(), String> {
    reserve(hwnd, cx)?.prepare_text(text)?.publish(hwnd, cx)
}

/// Capture the app-local offer on the UI thread. A competing copy must not
/// change the identity of an in-flight read or drop its export mid-decoding.
pub fn file_reader(
    hwnd: isize,
    cx: &App,
) -> impl FnOnce() -> Result<Vec<String>, String> + Send + 'static {
    let private = isolated();
    let selection = match cx.try_global::<Private>() {
        Some(Private::Files(files)) => Some(files.clone()),
        _ => None,
    };
    move || match (private, selection) {
        (false, _) => clipboard_paths(hwnd, None),
        (true, Some(FileList::Extracted(files))) => files.read_private(),
        (true, Some(FileList::Created(files))) => files.read_private(),
        (true, None) => Ok(Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_copy_stops_verification_and_invalidates_prior_generation() {
        let mut requests = Requests::default();
        let left = Arc::new(AtomicBool::new(false));
        let right = Arc::new(AtomicBool::new(false));
        let first = requests.advance(None, Arc::downgrade(&left));
        assert!(!left.load(Ordering::Acquire));
        let second = requests.advance(None, Arc::downgrade(&right));
        assert!(left.load(Ordering::Acquire));
        assert!(!right.load(Ordering::Acquire));
        assert!(first != second);
        let text = requests.advance(None, Weak::new());
        assert!(right.load(Ordering::Acquire));
        assert!(second != text);
        assert!(requests.latest == text);
    }

    #[test]
    fn clipboard_does_not_keep_a_closed_sheet_alive() {
        let mut requests = Requests::default();
        let cancel = Arc::new(AtomicBool::new(false));
        requests.advance(None, Arc::downgrade(&cancel));
        drop(cancel);
        assert!(requests.verification.upgrade().is_none());
        requests.advance(None, Weak::new());
    }
}
