use super::{Control, Entry, Event, Mode, Report, Status};
use qing_desktop::batch_resume::{
    self as journal, BatchMode, BatchPlan, BatchResumeState, Finished,
};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

pub enum Recovery {
    Empty,
    Ready(Box<Report>),
    Damaged,
    Unsupported,
}

pub fn load() -> Result<Recovery, String> {
    Ok(match journal::load_batch_resume()? {
        BatchResumeState::Empty => Recovery::Empty,
        BatchResumeState::Damaged => Recovery::Damaged,
        BatchResumeState::Unsupported => Recovery::Unsupported,
        BatchResumeState::Ready { record } => {
            let mode = match record.plan.mode {
                BatchMode::Extract => Mode::Extract,
                BatchMode::Smart => Mode::Smart,
                BatchMode::Deep => Mode::Deep,
            };
            let entries: Vec<Entry> = record
                .plan
                .entries
                .into_iter()
                .map(|item| {
                    let mut e = Entry::new(item.path, item.dest);
                    e.status = item.status;
                    e.has_output = item.has_output;
                    if e.status == Status::Interrupted {
                        e.message = "上次处理时中断，可能已写入部分文件，请核对输出目录。".into();
                    }
                    e
                })
                .collect();
            let destination = if mode == Mode::Deep
                && entries.iter().any(|e| e.dest != record.plan.destination)
            {
                String::new()
            } else {
                record.plan.destination
            };
            let mut report = Report::new(entries, destination, mode, record.plan.overwrite);
            report.revision = Some(record.revision);
            report.restored = true;
            Recovery::Ready(Box::new(report))
        }
    })
}

pub fn backup_damaged() -> Result<PathBuf, String> {
    journal::backup_damaged_batch_resume()
}

impl Report {
    /// Only the reviewed queue is removed. Produced files and originals stay
    /// untouched. A stale window cannot discard a newer revision.
    pub fn discard(&mut self) -> Result<(), String> {
        if self.active_deep().is_some() {
            return Err("请先继续或结束当前深度解压会话。".into());
        }
        if let Some(revision) = self.revision.as_ref() {
            if journal::take_batch_resume(revision.clone())?.is_none() {
                return Err("待继续记录已变化，请重新查看。".into());
            }
            self.revision = None;
        }
        for e in &mut self.entries {
            if e.status == Status::Pending {
                e.status = Status::Cancelled;
                e.message = "已放弃，未开始处理。".into();
            }
        }
        self.refresh();
        Ok(())
    }

    fn journal_plan(&self) -> Result<BatchPlan, String> {
        let mode = match self.mode {
            Mode::Test => return Err("检查任务不使用解压续跑记录。".into()),
            Mode::Extract => BatchMode::Extract,
            Mode::Smart => BatchMode::Smart,
            Mode::Deep => BatchMode::Deep,
        };
        if self
            .entries
            .iter()
            .any(|e| e.status == Status::Pending && e.selected.is_some())
        {
            return Err("仅重试跳过项时不可保存为整包续跑记录。".into());
        }
        let destination = if self.mode == Mode::Deep && self.destination.is_empty() {
            if self
                .entries
                .iter()
                .any(|e| Path::new(&e.path).parent() != Some(Path::new(&e.dest)))
            {
                return Err("原包目录与续跑记录不一致。".into());
            }
            self.entries.first().ok_or("没有输入文件。")?.dest.clone()
        } else {
            self.destination.clone()
        };
        if !Path::new(&destination).is_absolute()
            || self
                .entries
                .iter()
                .any(|e| !Path::new(&e.path).is_absolute() || !Path::new(&e.dest).is_absolute())
        {
            return Err("批量计划中包含无效路径。".into());
        }
        Ok(BatchPlan {
            mode,
            destination,
            overwrite: self.policy,
            entries: self
                .entries
                .iter()
                .map(|e| journal::Entry {
                    path: e.path.clone(),
                    dest: e.dest.clone(),
                    status: e.status,
                    has_output: e.has_output,
                })
                .collect(),
        })
    }
}

// Covers the gap between worker completion and admission of the next item.
// Main-window cancellation uses the same control as the batch window.
static ACTIVE: Mutex<Option<Control>> = Mutex::new(None);
pub(super) fn current_control() -> Option<Control> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub(super) struct Lease {
    revision: Option<String>,
    previous: Option<Finished>,
}

impl Lease {
    pub fn acquire(control: &Control) -> Result<Self, String> {
        let mut slot = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() || journal::running() {
            return Err("已有批次正在处理。".into());
        }
        *slot = Some(control.clone());
        journal::set_batch_resume_running(true, None);
        Ok(Self {
            revision: None,
            previous: None,
        })
    }

    pub fn begin(
        &mut self,
        report: &mut Report,
        emit: &mut impl FnMut(Event),
    ) -> Result<(), String> {
        if report.mode == Mode::Test {
            return Ok(());
        }
        if report
            .entries
            .iter()
            .any(|e| e.status == Status::Pending && e.selected.is_some())
        {
            if report.is_saved() {
                return Err("不能将已保存的整包记录用于选中项重试。".into());
            }
            warn(
                report,
                emit,
                "本次只处理选中的项目，关闭窗口后无法继续这次重试。".into(),
            );
            return Ok(());
        }
        let expected = report.journal_plan()?;
        let changed = "待继续项目已变化，请重新查看。";
        if let Some(revision) = report.revision.as_ref() {
            let saved =
                journal::begin_batch_resume_run(None, Some(revision.clone()))?.ok_or(changed)?;
            self.revision = Some(saved.revision);
            if saved.plan != expected {
                return Err("待继续项目与已确认的来源或目标不一致，请重新查看。".into());
            }
        } else {
            let saved = journal::begin_batch_resume_run(Some(expected), None)?.ok_or(changed)?;
            self.revision = Some(saved.revision);
        }
        report.revision = None;
        Ok(())
    }

    pub fn admit_deep(&mut self) -> Result<(), String> {
        journal::admit_deep_group(self.revision.as_deref().ok_or("未登记深度解压计划。")?)
    }
    pub fn admit(&mut self, index: usize) -> Result<(), String> {
        if let Some(revision) = &self.revision {
            journal::admit_batch_archive(
                revision.clone(),
                journal::Admission {
                    index,
                    previous: self.previous,
                },
            )?;
        }
        Ok(())
    }

    pub fn completed(&mut self, entry: &Entry) {
        self.previous = Some(Finished {
            status: entry.status,
            has_output: entry.has_output,
        });
    }

    pub fn seal(&mut self, report: &mut Report, emit: &mut impl FnMut(Event)) {
        let Some(revision) = &self.revision else {
            return;
        };
        settle(
            report,
            emit,
            revision,
            || journal::complete_batch_resume_run(revision),
            |plan| {
                journal::save_batch_resume(plan, None, Some(revision.clone()))
                    .map(|saved| saved.revision)
            },
        );
    }
}

// Admission is durable before dispatch. A stop in between can leave every
// on-disk item admitted while the worker still has pending work. Only the
// settled report may authorize cleanup, never the lease destructor.
fn settle(
    report: &mut Report,
    emit: &mut impl FnMut(Event),
    revision: &str,
    complete: impl FnOnce() -> Result<(), String>,
    save: impl FnOnce(BatchPlan) -> Result<String, String>,
) {
    let result = if report.summary.pending == 0
        && !report.entries.iter().any(|e| e.status == Status::Pending)
    {
        complete().map(|()| None)
    } else {
        report.journal_plan().and_then(save).map(Some)
    };
    match result {
        Ok(saved) => report.revision = saved,
        Err(e) => {
            // The active log may still be replayable. Never invent a new
            // queue or mark its last admitted item as definitely untouched.
            report.revision = Some(revision.to_owned());
            warn(
                report,
                emit,
                format!("未能结算续跑记录。请重新读取批次并核对结果。{e}"),
            );
        }
    }
}

#[cfg(test)]
mod retention;

impl Drop for Lease {
    fn drop(&mut self) {
        journal::set_batch_resume_running(false, self.revision.take());
        *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

pub(super) fn warn(report: &mut Report, emit: &mut impl FnMut(Event), warning: String) {
    emit(Event::Warning(warning.clone()));
    report.warnings.push(warning);
}
