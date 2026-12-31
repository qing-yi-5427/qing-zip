//! A single deep session groups volume members, protects all root inputs and
//! enforces the engine's cumulative work limits across the entire selection.
mod lines;

use super::{
    Control, DeepPause, Entry, Event, Mode, Policy, Report, Reviewed, Status,
    recovery::{Lease, warn},
    run::dispatch_with,
};
use qzip_core::{
    engine::{EngineOptions, deep_extract::Settings},
    operations::{OperationResponse, Request},
};
use qing_desktop::jobs::Snapshot;
use serde_json::Value;
use std::{path::Path, sync::Arc};

#[derive(Clone)]
pub struct DeepOptions {
    pub smart: bool,
    pub limits: Settings,
    pub recycle_after: bool,
    pub remember_password: bool,
}

impl Default for DeepOptions {
    fn default() -> Self {
        Self {
            smart: true,
            limits: Settings::default(),
            recycle_after: false,
            remember_password: false,
        }
    }
}

impl DeepOptions {
    pub fn check(&self, policy: Policy) -> Result<(), String> {
        if self.recycle_after && policy == Policy::Skip {
            return Err("跳过已有文件时必须保留原包。".into());
        }
        let s = &self.limits;
        if !(1..=64).contains(&s.depth)
            || !(1..=10_000).contains(&s.archives)
            || s.files == 0
            || s.bytes == 0
        {
            return Err(
                "深度范围为 1 到 64，压缩包数为 1 到 10000，文件数与解码上限应大于零。".into(),
            );
        }
        if s.recovery_directory
            .as_deref()
            .is_some_and(|p| !p.is_empty() && !Path::new(p).is_absolute())
        {
            return Err("恢复目录需要完整路径。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct DeepMember {
    pub node: usize,
    pub source: String,
    pub reason: String,
    pub ancestry: Vec<String>,
}

#[derive(Clone)]
pub struct DeepReceipt {
    pub outputs: Vec<String>,
    pub pending: Vec<DeepMember>,
    pub protected: Vec<String>,
    pub retained: Vec<String>,
    pub recycled: Vec<String>,
    pub retained_sources: Vec<String>,
    pub uncertain_sources: Vec<String>,
    pub recovery: Option<String>,
    pub summary: String,
    pub recycle_pending: bool,
    pub files: u64,
    pub archives: usize,
    pub finished: bool,
    pub partial: bool,
    pub cancelled: bool,
    pub closed: bool,
    pub session: u64,
    pub depth: usize,
    pub decoded_bytes: u64,
    pub matching: Vec<String>,
    pub publish_error: Option<String>,
    pub password_error: Option<String>,
    pub undiscovered: u64,
    indices: Arc<[usize]>,
}

fn strings(value: &Value, name: &str) -> Vec<String> {
    value[name]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

impl DeepReceipt {
    fn read(value: &Value, indices: Arc<[usize]>, cancelled: bool) -> Result<Self, String> {
        let pending = value["pending"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| {
                Ok(DeepMember {
                    node: v["node"].as_u64().ok_or("未能确认待处理的节点。")? as usize,
                    source: v["source"]
                        .as_str()
                        .or_else(|| v["name"].as_str())
                        .unwrap_or_default()
                        .into(),
                    ancestry: strings(v, "ancestry"),
                    reason: v["reason"].as_str().unwrap_or_default().into(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut summary = value["summary"]
            .as_str()
            .unwrap_or("深度解压已返回。")
            .to_owned();
        if let Some(error) = value["password_book_error"].as_str() {
            summary.push_str(&format!("\n{error}"))
        }
        Ok(Self {
            session: value["deep_session"]
                .as_u64()
                .ok_or("引擎未返回解压会话。")?,
            outputs: strings(value, "outputs"),
            pending,
            protected: strings(value, "protected_archives"),
            matching: strings(value, "retained_matching_files"),
            depth: value["max_depth"].as_u64().unwrap_or_default() as usize,
            decoded_bytes: value["decoded_bytes"].as_u64().unwrap_or_default(),
            undiscovered: value["undiscovered_sources"].as_u64().unwrap_or_default(),
            password_error: value["password_book_error"].as_str().map(str::to_owned),
            publish_error: value["publish_error"].as_str().map(str::to_owned),
            retained: strings(value, "retained_archives"),
            recycled: strings(value, "recycled_originals"),
            retained_sources: strings(value, "retained_originals"),
            uncertain_sources: strings(value, "uncertain_originals"),
            recovery: value["recovery_path"].as_str().map(str::to_owned),
            summary,
            recycle_pending: value["recycle_pending"] == true,
            files: value["files"].as_u64().unwrap_or(0),
            archives: value["archives"].as_u64().unwrap_or(0) as usize,
            finished: value["finished"] == true,
            partial: value["partial"] == true
                || value["recycle_error"].is_string()
                || value["recycle_uncertain"] == true
                || value["uncertain_originals"]
                    .as_array()
                    .is_some_and(|items| !items.is_empty()),
            cancelled: cancelled || value["cancelled"] == true,
            closed: value["session_closed"] == true,
            indices,
        })
    }

    pub fn complete(&self) -> bool {
        self.finished && !self.partial && !self.cancelled && !self.closed
    }

    fn status(&self) -> Status {
        if self.complete() {
            Status::Complete
        } else if self.cancelled && self.outputs.is_empty() {
            Status::Cancelled
        } else {
            Status::Partial
        }
    }

    fn pause(&self, first: &Entry) -> Option<DeepPause> {
        if self.closed || self.finished {
            return None;
        }
        let pending = self.pending.first();
        Some(DeepPause {
            session: self.session,
            node: pending.map(|item| item.node),
            source: pending.map_or_else(|| first.path.clone(), |item| item.source.clone()),
            reason: pending.map_or_else(|| self.summary.clone(), |item| item.reason.clone()),
            remaining: self.pending.len(),
        })
    }
}

pub enum DeepAction {
    Continue(Option<String>),
    Skip,
    End,
}

pub struct DeepAttempt {
    pub action: DeepAction,
    pub node: Option<usize>,
    pub policy: Policy,
    pub options: Option<DeepOptions>,
    pub confirmed: bool,
}

fn options(policy: Policy, password: Option<String>) -> EngineOptions {
    EngineOptions {
        overwrite: match policy {
            Policy::Rename => "rename",
            Policy::Error => "error",
            Policy::Skip => "skip",
            Policy::Overwrite => "overwrite",
        }
        .into(),
        password,
        ..Default::default()
    }
}

impl Reviewed {
    pub fn needs_confirmation(&self) -> bool {
        !self.conflicts().is_empty()
            || self.plan.mode() == Mode::Deep
                && (self.plan.policy() == Policy::Overwrite || self.plan.deep.recycle_after)
    }

    pub(super) fn deep_run(
        mut self,
        mut lease: Lease,
        control: &Control,
        mut emit: impl FnMut(Event),
    ) -> Result<Report, String> {
        let policy = self.plan.policy();
        let mut deep = self.plan.deep;
        let mut report = self.plan.report;
        let indices: Arc<[usize]> = report
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| (e.status == Status::Pending).then_some(i))
            .collect();
        let Some(&first) = indices.first() else {
            return Err("没有待处理的压缩包。".into());
        };
        let request = Request {
            operation: "deep-extract".into(),
            inputs: indices
                .iter()
                .map(|i| report.entries[*i].path.clone())
                .collect(),
            dest: report.destination.clone(),
            smart: deep.smart,
            deep: Some({
                deep.limits.dedicated_output = true;
                deep.limits
            }),
            options: options(policy, self.plan.deep_password.take()),
            ..Default::default()
        };
        if !control.stopping() {
            if let Err(error) = lease.admit_deep() {
                warn(
                    &mut report,
                    &mut emit,
                    format!("未能登记深度解压，本批次未派发。{error}"),
                );
            } else if !control.stopping() {
                emit(Event::Started {
                    index: first,
                    total: indices.len(),
                    path: report.entries[first].path.clone(),
                });
                if control.cancelled() {
                    for i in indices.iter().copied() {
                        report.entries[i].status = Status::Cancelled
                    }
                } else {
                    let result = dispatch_with(
                        request,
                        first,
                        control,
                        &mut emit,
                        deep.recycle_after,
                        deep.remember_password,
                        self.sources,
                    )
                    .and_then(|s| report.update_group(indices.clone(), s, &mut emit));
                    if let Err(error) = result {
                        for &i in indices.iter() {
                            let entry = &mut report.entries[i];
                            if control.cancelled() {
                                entry.status = Status::Cancelled;
                                entry.message = format!("深度解压已取消，请核对输出目录。{error}");
                            } else {
                                entry.failure(error.clone());
                            }
                            emit(Event::Finished {
                                index: i,
                                entry: entry.clone(),
                            });
                        }
                    }
                }
            }
        }
        report.refresh();
        lease.seal(&mut report, &mut emit);
        Ok(report)
    }
}

impl Report {
    fn update_group(
        &mut self,
        indices: Arc<[usize]>,
        snapshot: Snapshot,
        emit: &mut impl FnMut(Event),
    ) -> Result<(), String> {
        let Some(OperationResponse::Json(value)) = snapshot.result.as_deref() else {
            return Err(snapshot
                .error
                .unwrap_or_else(|| "未收到可核对的深度解压结果。".into()));
        };
        let receipt = DeepReceipt::read(value, indices.clone(), snapshot.status == "cancelled")?;
        let first = indices[0];
        for &i in indices.iter() {
            let e = &mut self.entries[i];
            e.status = receipt.status();
            // Several parts can represent one archive. The engine returns
            // output roots, not a per-part mapping. Never invent one.
            e.output = None;
            e.has_output = false;
            e.written = None;
            e.message.clear();
            if i == first {
                e.deep = receipt.pause(e);
                e.has_output = !receipt.outputs.is_empty();
                e.recovery = receipt.recovery.clone();
                e.message = receipt.summary.clone();
                if indices.len() == 1 {
                    e.output = receipt.outputs.first().cloned();
                    e.written = Some(receipt.files);
                }
            }
            emit(Event::Finished {
                index: i,
                entry: e.clone(),
            });
        }
        self.deep = Some(Arc::new(receipt));
        Ok(())
    }

    /// Compatibility path for the first pending node with no new authorizations.
    pub fn continue_deep(
        &mut self,
        action: DeepAction,
        control: &Control,
        emit: impl FnMut(Event),
    ) -> Result<(), String> {
        let node = self
            .active_deep()
            .ok_or("没有待处理的深度解压会话。")?
            .1
            .node;
        self.continue_deep_at(
            DeepAttempt {
                action,
                node,
                options: None,
                policy: Policy::Rename,
                confirmed: false,
            },
            control,
            emit,
        )
    }

    pub fn continue_deep_at(
        &mut self,
        attempt: DeepAttempt,
        control: &Control,
        mut emit: impl FnMut(Event),
    ) -> Result<(), String> {
        let (index, pause) = self.active_deep().ok_or("没有待处理的深度解压会话。")?;
        let receipt = self.deep.as_deref().ok_or("没有可用的深度解压回执。")?;
        let indices = receipt.indices.clone();
        let end = matches!(attempt.action, DeepAction::End);
        let skip = matches!(attempt.action, DeepAction::Skip);
        let password = match attempt.action {
            DeepAction::Continue(p) => p.filter(|s| !s.is_empty()),
            _ => None,
        };
        let node = attempt.node;
        if !end && node.is_some() && !receipt.pending.iter().any(|item| Some(item.node) == node) {
            return Err("待处理节点已变化。".into());
        }
        if node.is_none() && (skip || password.is_some()) {
            return Err("当前没有可跳过或提供密码的成员。".into());
        }
        let mut recycle = false;
        let mut remember = false;
        let mut limits = None;
        if let Some(opts) = attempt.options.filter(|_| !end) {
            opts.check(attempt.policy)?;
            recycle = !skip && receipt.recycle_pending && opts.recycle_after;
            remember = !skip && opts.remember_password;
            if node.is_some() {
                limits = Some(opts.limits)
            }
        }
        if !end && !attempt.confirmed && (recycle || attempt.policy == Policy::Overwrite) {
            return Err("请确认将要替换或回收的文件。".into());
        }
        let request = Request {
            operation: if end { "deep-discard" } else { "deep-resume" }.into(),
            deep_session: Some(pause.session),
            deep_node: node,
            deep_skip: skip,
            deep: limits,
            options: options(attempt.policy, password),
            ..Default::default()
        };
        let _lease = Lease::acquire(control)?;
        emit(Event::Started {
            index,
            total: indices.len(),
            path: self.entries[index].path.clone(),
        });
        let snapshot = dispatch_with(request, index, control, &mut emit, recycle, remember, None)?;
        self.update_group(indices, snapshot, &mut emit)?;
        self.policy = attempt.policy;
        self.refresh();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_unknown_source_is_neither_confirmed_retained_nor_recycled() {
        let value = json!({
            "deep_session": 9,
            "finished": true,
            "outputs": ["out"],
            "recycled_originals": ["first.zip"],
            "uncertain_originals": ["second.zip"],
            "retained_originals": ["third.zip"]
        });
        let report = DeepReceipt::read(&value, Arc::from([0, 1, 2]), false).unwrap();
        assert!(!report.complete());
        assert!(matches!(report.status(), Status::Partial));
        assert_eq!(report.outputs, ["out"]);
        assert_eq!(report.recycled, ["first.zip"]);
        assert_eq!(report.uncertain_sources, ["second.zip"]);
        assert_eq!(report.retained_sources, ["third.zip"]);
    }
}
