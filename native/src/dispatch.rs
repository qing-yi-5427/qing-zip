//! Typed desktop requests and completion events. One short-lived waiter per
//! admitted operation sleeps on the service condition variable. No idle tick.
mod cancellation;
pub use cancellation::discard_cancelled_listing;
pub mod creation;
pub mod outcome;
mod verification;
use verification::drive;
pub mod volumes;
use async_channel::{Receiver, Sender};
use qing_desktop::{
    jobs::{self, ArchiveListing},
    startup_listing,
};
use qing_model::Browser;
use qzip_core::{
    engine::Progress,
    operations::{OperationResponse, Request},
};
use serde_json::Value;
use std::sync::{Arc, Mutex, atomic::AtomicBool};

#[derive(Default, Clone)]
pub struct Ticket {
    pub request: Request,
    pub recycle: bool,
    pub shell_sources: Option<qing_desktop::deep_extract::ReviewedSources>,
    pub remember: bool,
    pub claim_startup: bool,
    pub verify_created: bool,
    pub writeback: Option<Arc<qing_desktop::nested::WritebackReview>>,
}

pub fn request(operation: &str, path: &str) -> Request {
    Request {
        operation: operation.into(),
        path: path.into(),
        ..Default::default()
    }
}

impl From<Request> for Ticket {
    fn from(request: Request) -> Self {
        Self {
            request,
            ..Default::default()
        }
    }
}
impl Ticket {
    pub fn writeback(
        path: &str,
        external: bool,
        review: Arc<qing_desktop::nested::WritebackReview>,
    ) -> Self {
        let operation = if external {
            "external-save"
        } else {
            "nested-save"
        };
        Self {
            request: request(operation, path),
            writeback: Some(review),
            ..Default::default()
        }
    }
    pub fn listing(
        path: &str,
        password: Option<String>,
        codepage: Option<u32>,
        startup: bool,
    ) -> Self {
        let mut r = request("list", path);
        r.detect_header_encryption = true;
        r.capture_revision = true;
        r.options.password = password;
        r.options.codepage = codepage;
        Ticket {
            request: r,
            claim_startup: startup,
            ..Default::default()
        }
    }
}

pub struct Loaded {
    pub listing: ArchiveListing,
    pub browser: Browser,
}
impl Loaded {
    pub fn new(listing: ArchiveListing) -> Self {
        let browser = Browser::new(listing.entries.clone());
        Self { listing, browser }
    }
}

pub enum Output {
    Directory(Box<Loaded>),
    Receipt(Value),
}
pub struct Failure {
    pub message: String,
    pub cancelled: bool,
    pub progress: Progress,
    pub receipt: Option<Value>,
}
impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            cancelled: false,
            progress: Progress::default(),
            receipt: None,
        }
    }
}
pub enum Event {
    Progress(Progress),
    Finished(Result<Output, Box<Failure>>),
}

#[derive(Clone, Default)]
pub struct Control {
    cancel: Arc<AtomicBool>,
    active: Arc<Mutex<u64>>,
}

/// Read-only conflict reviews may describe a recycle choice. Never start
/// its worker under an isolated profile, even through a secondary sheet
/// or another admission path. The desktop service has its own final guard.
pub fn check_extraction_context(ticket: &Ticket) -> Result<(), String> {
    if ticket.recycle && crate::preferences::isolated() {
        return Err("隔离测试保留所有原包，无法执行回收。".into());
    }
    Ok(())
}

fn start_service(ticket: Ticket) -> Result<u64, String> {
    let mut request = ticket.request;
    if let Some(sources) = ticket.shell_sources {
        if !ticket.recycle || request.operation != "deep-extract" || !request.inputs.is_empty() {
            return Err("快捷解压请求已变化，请重新选择原包。".into());
        }
        request.inputs.push(request.path.clone());
        return qing_desktop::start_reviewed_deep_operation(request, sources, ticket.remember);
    }
    qing_desktop::start_operation(request, Some(ticket.recycle), Some(ticket.remember), None)
}

pub fn run(ticket: Ticket) -> Result<(Control, Receiver<Event>), String> {
    check_extraction_context(&ticket)?;
    spawn_waiter(move |control, events| drive(ticket, control, events))
}

/// A confirmed extraction stays in its sheet until the *actual* registry
/// admission completes. Call only from a background task. The waiter is
/// created first so an admitted write always has a receipt consumer.
pub fn submit_extraction(ticket: Ticket) -> Result<(Control, Receiver<Event>), String> {
    check_extraction_context(&ticket)?;
    if !matches!(
        ticket.request.operation.as_str(),
        "extract" | "deep-extract"
    ) {
        return Err("此请求不是解压任务。".into());
    }
    let (reply, admission) = std::sync::mpsc::sync_channel(1);
    let live = spawn_waiter(move |ctl, events| {
        let started = start_service(ticket);
        match started {
            Err(e) => {
                let _ = reply.send(Err(e.clone()));
                Err(Box::new(Failure::from(e)))
            }
            Ok(id) => {
                if reply.send(Ok(())).is_err() {
                    let _ = jobs::cancel_operation(id);
                }
                await_job(id, false, ctl, events, None)
            }
        }
    })?;
    admission
        .recv()
        .map_err(|_| "解压调度异常中断。".to_owned())??;
    Ok(live)
}

/// Send a selection through the same controlled extractor as the shell.
/// Snapshotting Browser shares the index and the selection. Even Ctrl+A never
/// expands member strings on the foreground thread.
pub fn prepare_drag(
    token: String,
    mut req: Request,
    source: Browser,
) -> Result<(Control, Receiver<Event>), String> {
    spawn_waiter(move |control, events| {
        if control.cancelling() {
            return Err(cancelled_drag());
        }
        let fail = |message: String| Box::new(Failure::from(message));
        source.check_paths().map_err(fail)?;
        if req.operation != "extract"
            || !req.require_selection
            || req
                .options
                .reviewed_archive
                .as_deref()
                .is_none_or(str::is_empty)
        {
            return Err(fail("无法确认拖出文件的归档版本。".into()));
        }
        req.options.selected = source.selected_names();
        if control.cancelling() {
            return Err(cancelled_drag());
        }
        let id = match qing_desktop::drag::start_drag_preparation(token.clone(), req) {
            Ok(id) => id,
            Err(e) if control.cancelling() || e == "已取消拖放" => {
                return Err(cancelled_drag());
            }
            Err(e) => return Err(fail(e)),
        };
        let result = await_job(id, false, control, events, None);
        if result.is_err() || events.is_closed() || control.cancelling() {
            let _ = qing_desktop::drag::discard_drag(token);
        }
        result
    })
}
fn cancelled_drag() -> Box<Failure> {
    Box::new(Failure {
        cancelled: true,
        ..Failure::from("已取消拖放".to_owned())
    })
}
fn spawn_waiter(
    work: impl FnOnce(&Control, &Sender<Event>) -> Result<Output, Box<Failure>> + Send + 'static,
) -> Result<(Control, Receiver<Event>), String> {
    let (tx, rx) = async_channel::bounded(4);
    let control = Control::default();
    let waiter = control.clone();
    std::thread::Builder::new()
        .name("archive-receipt".into())
        .spawn(move || {
            let done = work(&waiter, &tx);
            let _ = tx.send_blocking(Event::Finished(done));
        })
        .map_err(|e| e.to_string())?;
    Ok((control, rx))
}

// A finished snapshot normally becomes the only owner after the job
// registry releases it. Preserve the copy path for concurrent observers.
fn receipt(value: Option<Arc<OperationResponse>>) -> Option<Value> {
    match Arc::try_unwrap(value?) {
        Ok(OperationResponse::Json(v)) => Some(v),
        Ok(OperationResponse::Listing { .. }) => None,
        Err(shared) => match shared.as_ref() {
            OperationResponse::Json(v) => Some(v.clone()),
            OperationResponse::Listing { .. } => None,
        },
    }
}

fn execute(
    ticket: Ticket,
    ctl: &Control,
    events: &Sender<Event>,
    phase: Option<&str>,
) -> Result<Output, Box<Failure>> {
    let fail = |s: String| Box::new(Failure::from(s));
    if ctl.cancelling() {
        return Err(Box::new(Failure {
            cancelled: true,
            ..Failure::from("已取消".to_owned())
        }));
    }
    let req = &ticket.request;
    let list = req.operation == "list";
    let id = if matches!(req.operation.as_str(), "nested-save" | "external-save") {
        let review = ticket
            .writeback
            .ok_or_else(|| fail("请重新核对写回范围。".into()))?;
        qing_desktop::jobs::start_reviewed_writeback(ticket.request, review)
    } else if ticket.claim_startup
        && list
        && req.options.password.is_none()
        && req.options.codepage.is_none()
        && req.password_id.is_none()
    {
        startup_listing::start_queued_archive_listing(ticket.request.path, None)
    } else {
        start_service(ticket)
    }
    .map_err(fail)?;
    await_job(id, list, ctl, events, phase)
}

fn await_job(
    id: u64,
    list: bool,
    ctl: &Control,
    events: &Sender<Event>,
    phase: Option<&str>,
) -> Result<Output, Box<Failure>> {
    let fail = |s: String| Box::new(Failure::from(s));
    ctl.attach(id, jobs::cancel_operation);
    let terminal = loop {
        let snapshot = match jobs::wait_operation(id, Some(true)) {
            Ok(s) => s,
            Err(e) => {
                let _ = jobs::cancel_operation(id);
                break Err(fail(e));
            }
        };
        if snapshot.status == "running" {
            let mut progress = snapshot.progress;
            if let Some(phase) = phase {
                progress.context = Some(phase.to_owned());
            }
            if events.is_closed() || ctl.cancelling() {
                let _ = jobs::cancel_operation(id);
            } else {
                let _ = events.try_send(Event::Progress(progress));
            }
            continue;
        }
        break Ok(snapshot);
    };
    // Listing ownership must transfer before releasing the registry slot.
    // JSON receipts can move out of the final snapshot after release.
    let listing = if list && terminal.as_ref().is_ok_and(|s| s.status == "complete") {
        Some(ctl.load_listing(|| jobs::take_archive_listing(id)))
    } else {
        None
    };
    ctl.detach(id);
    let _ = jobs::forget_operation(id);
    if let Some(result) = listing {
        return result;
    }
    let snapshot = terminal?;
    if snapshot.status != "complete" {
        return Err(Box::new(Failure {
            cancelled: snapshot.status == "cancelled",
            message: snapshot.error.unwrap_or_else(|| "任务已停止".into()),
            progress: snapshot.progress,
            receipt: receipt(snapshot.result),
        }));
    }
    receipt(snapshot.result)
        .map(Output::Receipt)
        .ok_or_else(|| fail("未收到任务结果".into()))
}

/// The UI keeps the revision the user last saw until the new directory is
/// loaded. The service rechecks it even for an edit from another process.
pub struct ArchiveChanged(pub String);
impl gpui::Global for ArchiveChanged {}
pub fn archive_changed(path: &str, cx: &mut gpui::App) {
    cx.set_global(ArchiveChanged(path.to_owned()));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_receipt_moves_the_json_and_preserves_shared_observers() {
        let value = Value::String("content".repeat(20_000));
        let address = value.as_str().unwrap().as_ptr();
        let owned = Arc::new(OperationResponse::Json(value));
        let moved = receipt(Some(owned)).unwrap();
        assert_eq!(address, moved.as_str().unwrap().as_ptr());

        let observer = Arc::new(OperationResponse::Json(moved));
        let snapshot = receipt(Some(observer.clone())).unwrap();
        let OperationResponse::Json(original) = observer.as_ref() else {
            panic!()
        };
        assert_ne!(address, snapshot.as_str().unwrap().as_ptr());
        assert_eq!(original, &snapshot);
        assert!(receipt(None).is_none());
    }

    #[test]
    fn typed_empty_listing_moves_out_and_releases_registry() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("资料.zip");
        let mut bytes = [0; 22];
        bytes[..4].copy_from_slice(b"PK\x05\x06");
        std::fs::write(&file, bytes).unwrap();
        let (control, events) =
            run(Ticket::listing(file.to_str().unwrap(), None, None, false)).unwrap();
        while let Ok(e) = events.recv_blocking() {
            match e {
                Event::Progress(_) => continue,
                Event::Finished(Ok(Output::Directory(data))) => {
                    assert_eq!(data.browser.len(), 0);
                    assert!(Arc::ptr_eq(data.browser.entries(), &data.listing.entries));
                    assert!(
                        data.listing
                            .archive_revision
                            .as_deref()
                            .is_some_and(|v| !v.is_empty())
                    );
                    assert_eq!(*control.active.lock().unwrap(), 0);
                    return;
                }
                Event::Finished(Err(e)) => panic!("{}", e.message),
                _ => panic!("unexpected result"),
            }
        }
        panic!("worker exited without an event");
    }
}
