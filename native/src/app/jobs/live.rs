//! Refresh only the work currently visible in this window. The compact
//! status bar does not need a redraw for every decoded file.
use super::*;

fn counts(p: &Progress) -> Option<(usize, usize, Option<u64>, Option<u64>)> {
    p.work
        .as_ref()
        .map(|w| (w.items_done, w.items_total, w.bytes_done, w.bytes_total))
}
fn depth(p: &Progress) -> Option<(usize, &str)> {
    p.deep.as_ref().map(|d| (d.depth, d.archive.as_str()))
}

fn cancellation_wait(phase: &str, cancelling: bool) -> Option<&'static str> {
    if phase == "recycling" {
        Some("请等待回收完成")
    } else if phase == qzip_core::engine::REPAIR_PUBLISHING {
        Some("等待副本保存")
    } else if cancelling {
        Some("正在取消")
    } else {
        None
    }
}

impl Job {
    pub(in crate::app) fn cancel_wait(&self) -> Option<&'static str> {
        cancellation_wait(&self.progress.phase, self.cancelling())
    }

    pub(super) fn observe(&mut self, next: Progress, visible: bool, status: bool) -> bool {
        let previous = &self.progress;
        let elapsed = self.start.elapsed();
        let current = self.creation.as_ref().map_or(0, |c| c.series.current());
        let percent = self.tracker.percent();
        self.tracker.observe(previous, &next, current, elapsed);
        let changed = percent != self.tracker.percent();
        let refresh = visible
            && (changed
                || self.visible_second != elapsed.as_secs()
                || previous.message != next.message
                || previous.context != next.context
                || previous.phase != next.phase
                || counts(previous) != counts(&next)
                || depth(previous) != depth(&next));
        self.visible_second = elapsed.as_secs();
        self.progress = next;
        refresh || (status && changed)
    }

    pub(super) fn cancelling(&self) -> bool {
        self.control.as_ref().is_some_and(Control::cancelling)
    }

    pub(in crate::app) fn short_status(&self) -> String {
        if self.cancelling() {
            return "正在取消".into();
        }
        self.tracker
            .percent()
            .map_or_else(|| "进行中".into(), |n| format!("{n}%"))
    }

    pub(super) fn estimate(&self) -> Option<String> {
        if !self.running() || self.cancelling() {
            return None;
        }
        self.tracker.timing(&self.progress, self.start.elapsed())
    }

    pub(super) fn quantities(&self) -> Option<String> {
        activity::quantities(&self.progress)
    }

    fn current(&self) -> Option<String> {
        activity::current(&self.progress)
    }

    pub(in crate::app) fn activity_text(&self) -> String {
        let mut text = self.headline();
        if !self.cancelling()
            && let Some(n) = self.tracker.percent()
        {
            text.push_str(&format!("  ·  本阶段 {n}%"));
        }
        for line in [self.current(), self.quantities(), self.estimate()]
            .into_iter()
            .flatten()
        {
            text.push_str("\r\n");
            text.push_str(&line);
        }
        text
    }
}

impl Work {
    pub(in crate::app) fn live_activity(&self, id: u64) -> Div {
        let Some(job) = self.job(id) else {
            return div();
        };
        let t = self.t;
        let summary = if job.cancelling() {
            "正在等待当前步骤安全结束".to_owned()
        } else {
            job.tracker
                .percent()
                .map_or_else(|| "进度待定".to_owned(), |n| format!("本阶段 {n}%"))
        };
        col()
            .w_full()
            .relative()
            .flex_none()
            .gap(px(8.))
            .child(self.ax.text(job.activity_text(), accesskit::Role::Label))
            .child(
                row()
                    .child(label(job.headline(), t.ink))
                    .child(space())
                    .child(sub(summary, t)),
            )
            .child(job.meter(t, &self.ax))
            .when_some(job.current(), |e, name| {
                e.child(fixed_text(name, t.secondary))
            })
            .when_some(job.quantities(), |e, quantities| {
                e.child(label(quantities, t.ink))
            })
            .when_some(job.estimate(), |e, text| e.child(sub(text, t)))
    }
}

#[cfg(test)]
mod tests {
    use super::cancellation_wait;

    #[test]
    fn recycling_never_offers_cancel_or_claims_cancellation() {
        assert_eq!(cancellation_wait("extracting", false), None);
        assert_eq!(cancellation_wait("extracting", true), Some("正在取消"));
        for cancelling in [false, true] {
            assert_eq!(
                cancellation_wait(qzip_core::engine::REPAIR_PUBLISHING, cancelling),
                Some("等待副本保存")
            );
            assert_eq!(
                cancellation_wait("recycling", cancelling),
                Some("请等待回收完成")
            );
        }
    }
}
