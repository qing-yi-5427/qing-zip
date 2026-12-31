//! Lightweight history hint. A click always reloads the queue, and starting
//! a run still requires the journal lease and revision comparison.
use super::*;

#[derive(Default)]
pub struct HistoryProbe {
    generation: u64,
    visible: bool,
    pub label: Option<String>,
}
impl Global for HistoryProbe {}

impl HistoryProbe {
    pub fn visit(visible: bool, cx: &mut App) {
        let previous = cx.try_global::<Self>();
        if !visible && !previous.is_some_and(|p| p.visible) {
            return;
        }
        let generation = previous.map_or(1, |p| p.generation.wrapping_add(1));
        cx.set_global(Self {
            generation,
            visible,
            label: None,
        });
        if !visible {
            return;
        }
        let task = cx.background_executor().spawn(async {
            use qing_desktop::batch_resume::{BatchResumeState, Status, load_batch_resume};
            Some(match load_batch_resume() {
                Ok(BatchResumeState::Empty) => return None,
                Ok(BatchResumeState::Ready { record }) => {
                    let count = |s| record.plan.entries.iter().filter(|e| e.status == s).count();
                    let pending = count(Status::Pending);
                    let interrupted = count(Status::Interrupted);
                    if interrupted > 0 {
                        format!("查看中断批次  ·  {interrupted} 项曾中断，{pending} 项未开始")
                    } else {
                        format!("继续批量解压  ·  {pending} 项未开始")
                    }
                }
                Ok(BatchResumeState::Damaged) => "备份损坏的批次记录…".into(),
                Ok(BatchResumeState::Unsupported) => "查看无法识别的批次记录…".into(),
                Err(_) => "重新读取批次记录…".into(),
            })
        });
        cx.spawn(async move |cx| {
            let label = task.await;
            let _ = cx.update(|cx| {
                if cx
                    .try_global::<Self>()
                    .is_some_and(|p| p.visible && p.generation == generation)
                {
                    cx.set_global(Self {
                        generation,
                        visible: true,
                        label,
                    });
                }
            });
        })
        .detach();
    }
    pub(super) fn changed(cx: &mut App) {
        if cx.try_global::<Self>().is_some_and(|p| p.visible) {
            Self::visit(true, cx);
        }
    }
}
