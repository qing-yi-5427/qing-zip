use super::{
    Entry, Mode, Report, Reviewed, Status,
    recovery::{Lease, current_control, warn},
};
use qzip_core::{
    engine::{JobControl, Progress},
    operations::Request,
};
use qing_desktop::{
    jobs::{self, Snapshot},
    start_operation,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
struct State {
    stop: AtomicBool,
    worker: crate::dispatch::Control,
    review: JobControl,
}

/// One control per review/run. stop() pauses admission, cancel() also signals
/// the worker. The post-publication check covers cancellation during spawn.
#[derive(Clone, Default)]
pub struct Control(Arc<State>);

impl Control {
    pub fn stop(&self) {
        self.0.stop.store(true, Ordering::SeqCst);
    }
    pub fn cancel(&self) {
        let _ = self.request_cancel();
    }
    pub(super) fn request_cancel(&self) -> Result<(), String> {
        self.cancel_with(jobs::cancel_operation)
    }
    fn cancel_with(&self, signal: impl FnOnce(u64) -> Result<(), String>) -> Result<(), String> {
        // Stop admitting new archives even if the active one is already
        // recycling. Only the worker may acknowledge its own cancellation.
        self.stop();
        self.0.review.cancel();
        self.0.worker.cancel_with(signal)
    }
    pub fn stopping(&self) -> bool {
        self.0.stop.load(Ordering::SeqCst)
    }
    pub fn cancelled(&self) -> bool {
        self.0.worker.cancelling()
    }
    pub(super) fn review_control(&self) -> JobControl {
        self.0.review.clone()
    }
}

pub fn cancel_active() {
    if let Some(control) = current_control() {
        control.cancel();
    }
}

pub enum Event {
    Started {
        index: usize,
        total: usize,
        path: String,
    },
    Progress {
        index: usize,
        id: u64,
        progress: Progress,
    },
    Finished {
        index: usize,
        entry: Entry,
    },
    Warning(String),
}

struct Worker<'a> {
    id: u64,
    control: &'a Control,
    done: bool,
}
impl Drop for Worker<'_> {
    fn drop(&mut self) {
        self.control.0.worker.detach(self.id);
        if !self.done {
            let _ = jobs::cancel_operation(self.id);
            while let Ok(s) = jobs::wait_operation(self.id, None) {
                if s.status != "running" {
                    break;
                }
            }
        }
        let _ = jobs::forget_operation(self.id);
    }
}

fn dispatch(
    req: Request,
    index: usize,
    control: &Control,
    emit: &mut impl FnMut(Event),
) -> Result<Snapshot, String> {
    dispatch_with(req, index, control, emit, false, false, None)
}
pub(super) fn dispatch_with(
    req: Request,
    index: usize,
    control: &Control,
    emit: &mut impl FnMut(Event),
    recycle: bool,
    remember: bool,
    sources: Option<qing_desktop::deep_extract::ReviewedSources>,
) -> Result<Snapshot, String> {
    if recycle && crate::preferences::isolated() {
        return Err("隔离运行时不回收原包。".into());
    }
    let id = if recycle && req.operation == "deep-extract" {
        qing_desktop::start_reviewed_deep_operation(
            req,
            sources.ok_or("请先核对本批原包。")?,
            remember,
        )?
    } else {
        start_operation(req, Some(recycle), Some(remember), Some(false))?
    };
    let mut worker = Worker {
        id,
        control,
        done: false,
    };
    control.0.worker.attach(id, jobs::cancel_operation);
    loop {
        let snapshot = jobs::wait_operation(id, None)?;
        if snapshot.status != "running" {
            worker.done = true;
            return Ok(snapshot);
        }
        emit(Event::Progress {
            index,
            id,
            progress: snapshot.progress,
        });
    }
}

impl Reviewed {
    pub fn run(
        mut self,
        allow_replace: bool,
        control: &Control,
        mut emit: impl FnMut(Event),
    ) -> Result<Report, String> {
        if self.needs_confirmation() && !allow_replace {
            return Err("尚未确认替换或回收，本批次未开始。".into());
        }
        // Discard the potentially large review inventory before decoding.
        self.release_review();
        let mut lease = Lease::acquire(control)?;
        lease.begin(&mut self.plan.report, &mut emit)?;
        if self.plan.mode() == Mode::Deep {
            return self.deep_run(lease, control, emit);
        }
        let total = self.plan.entries().len();
        for index in 0..total {
            if control.stopping() {
                break;
            }
            if self.plan.entries()[index].status != Status::Pending {
                continue;
            }
            if let Err(error) = lease.admit(index) {
                warn(
                    &mut self.plan.report,
                    &mut emit,
                    format!("续跑记录未能安全更新。已停止开始新的压缩包。{error}"),
                );
                break;
            }
            if control.stopping() {
                break;
            }
            emit(Event::Started {
                index,
                total,
                path: self.plan.entries()[index].path.clone(),
            });
            let mode = self.plan.mode();
            let outcome = if control.cancelled() {
                None
            } else {
                Some(
                    self.take_request(index)
                        .and_then(|req| dispatch(req, index, control, &mut emit)),
                )
            };
            let entry = &mut self.plan.report.entries[index];
            match outcome {
                Some(Ok(snapshot)) => entry.record(mode, snapshot),
                Some(Err(error)) => entry.failure(error),
                None => {
                    entry.status = Status::Cancelled;
                    entry.message = "已取消，未写入文件。".into();
                }
            }
            lease.completed(entry);
            emit(Event::Finished {
                index,
                entry: entry.clone(),
            });
            if entry.status == Status::Cancelled {
                break;
            }
        }
        let mut report = self.plan.report;
        report.refresh();
        lease.seal(&mut report, &mut emit);
        Ok(report)
    }
}

#[cfg(test)]
mod cancellation;
