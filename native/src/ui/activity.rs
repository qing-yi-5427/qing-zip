//! Progress belongs to one engine phase of one operation. A completed
//! decode does not mean that testing or publishing has finished.
use super::{Palette, accessibility::Accessibility, bytes, caption, leaf, row};
use gpui::{prelude::*, *};
use qzip_core::engine::{Progress, REPAIR_PUBLISHING};
use std::time::Duration;
mod labels;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Bytes,
    Files,
    Engine,
}

fn amount(p: &Progress) -> Option<(Unit, u64, u64)> {
    if matches!(
        p.phase.as_str(),
        "complete"
            | "recycling"
            | REPAIR_PUBLISHING
            | "iso-staging"
            | "iso-image"
            | "iso-finalizing"
    ) {
        return None;
    }
    if let Some(w) = &p.work {
        if let (Some(done), Some(total)) = (w.bytes_done, w.bytes_total)
            && total > 0
        {
            return Some((Unit::Bytes, done.min(total), total));
        }
        if w.items_total != 0 {
            return Some((
                Unit::Files,
                w.items_done.min(w.items_total) as u64,
                w.items_total as u64,
            ));
        }
    }
    if p.phase == "listing" && p.message == "Identifying archive directory" {
        return None;
    }
    p.percent.map(|n| (Unit::Engine, n.into(), 100))
}

fn bounded_percent(done: u64, total: u64) -> u8 {
    (u128::from(done) * 100 / u128::from(total)).min(99) as u8
}

pub(crate) fn current_percent(p: &Progress) -> Option<u8> {
    amount(p).map(|(_, done, total)| bounded_percent(done, total))
}

fn same_phase(a: &Progress, b: &Progress) -> bool {
    let deep = |p: &Progress| p.deep.as_ref().map(|d| d.depth);
    a.phase == b.phase
        && a.context == b.context
        && deep(a) == deep(b)
        && a.deep.as_ref().map(|d| &d.archive) == b.deep.as_ref().map(|d| &d.archive)
        && a.work.as_ref().map(|w| w.items_total) == b.work.as_ref().map(|w| w.items_total)
}

struct Sample {
    bytes: u64,
    at: Duration,
    per_second: f64,
}

#[derive(Default)]
pub struct Tracker {
    step: usize,
    source: Option<(Unit, u64)>,
    value: Option<u8>,
    rate: Option<Sample>,
}

impl Tracker {
    pub fn observe(&mut self, old: &Progress, new: &Progress, step: usize, elapsed: Duration) {
        let Some((unit, done, total)) = amount(new) else {
            *self = Self::default();
            return;
        };
        if self.step != step || self.source != Some((unit, total)) || !same_phase(old, new) {
            self.step = step;
            self.source = Some((unit, total));
            self.value = None;
            self.rate = None;
        }
        let percent = bounded_percent(done, total);
        self.value = Some(self.value.unwrap_or_default().max(percent));
        if unit != Unit::Bytes {
            return;
        }
        let mut per_second = 0.0;
        if let Some(prev) = &self.rate
            && done >= prev.bytes
            && !old
                .work
                .as_ref()
                .and_then(|w| w.bytes_done)
                .is_some_and(|n| n > done)
        {
            let span = elapsed.saturating_sub(prev.at);
            if span < Duration::from_millis(750) || done == prev.bytes {
                return;
            }
            per_second = (done - prev.bytes) as f64 / span.as_secs_f64();
        }
        self.rate = Some(Sample {
            bytes: done,
            at: elapsed,
            per_second,
        });
    }

    /// Never use this value for a terminal status. Only the final receipt
    /// knows whether the task succeeded, was cancelled or retained output.
    pub fn percent(&self) -> Option<u8> {
        self.value
    }

    pub fn estimate(&self, p: &Progress, elapsed: Duration) -> Option<(u64, u64)> {
        let (Unit::Bytes, done, total) = amount(p)? else {
            return None;
        };
        let rate = self.rate.as_ref()?;
        if rate.per_second <= 0.
            || done >= total
            || elapsed.saturating_sub(rate.at) >= Duration::from_millis(2500)
        {
            return None;
        }
        let remaining = ((total - done) as f64 / rate.per_second).ceil() as u64;
        Some(((rate.per_second.round() as u64).max(1), remaining))
    }

    pub fn timing(&self, progress: &Progress, elapsed: Duration) -> Option<String> {
        let (speed, seconds) = self.estimate(progress, elapsed)?;
        let span = match seconds {
            0..=59 => format!("{seconds} 秒"),
            60..=3599 => format!("{} 分钟", seconds.div_ceil(60)),
            _ => format!("{} 小时", seconds.div_ceil(3600)),
        };
        Some(format!(
            "{}/秒  ·  本阶段还需约 {span}",
            super::bytes(speed)
        ))
    }
}

pub fn quantities(progress: &Progress) -> Option<String> {
    let work = progress.work.as_ref()?;
    let files =
        (work.items_total > 0).then(|| format!("{} / {} 项", work.items_done, work.items_total));
    let sizes = work
        .bytes_done
        .zip(work.bytes_total)
        .filter(|(_, total)| *total > 0)
        .map(|(done, total)| format!("{} / {}", bytes(done), bytes(total)));
    match (files, sizes) {
        (Some(a), Some(b)) => Some(format!("{a}    {b}")),
        (a, b) => a.or(b),
    }
}

pub fn current(progress: &Progress) -> Option<String> {
    let name = labels::message(progress).map(caption);
    if progress.phase == "deep-inspect" && name.is_some() {
        // The engine already includes the one-based depth and full lineage.
        return name;
    }
    let prefix = if let Some(d) = &progress.deep {
        Some(format!(
            "第 {} 层  ·  {}",
            d.depth,
            caption(leaf(&d.archive))
        ))
    } else {
        progress
            .context
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(caption)
    };
    match (prefix, name) {
        (Some(prefix), Some(name)) if name != prefix => Some(format!("{prefix}  ·  {name}")),
        (a, b) => a.or(b),
    }
}

pub fn meter<T: Clone + std::fmt::Debug + 'static>(
    ax: &Accessibility<T>,
    name: String,
    percent: Option<u8>,
    t: Palette,
    color: Hsla,
) -> Div {
    let portion = f32::from(percent.unwrap_or_default()) / 100.;
    row()
        .relative()
        .child(ax.progress(name, percent))
        .w_full()
        .flex_none()
        .rounded(px(4.))
        .overflow_hidden()
        .h(px(5.))
        .bg(t.hover)
        .child(
            div()
                .h_full()
                .rounded(px(4.))
                .bg(color)
                .w(relative(portion)),
        )
}

pub fn status(state: &str, t: Palette) -> (&'static str, Hsla) {
    match state {
        "失败" => ("failed", t.red),
        "需处理" | "部分完成" => ("attention", t.gold),
        "已取消" | "已结束" => ("stopped", t.muted),
        "已完成" => ("completed", t.green),
        "运行中" => ("tasks", t.accent),
        _ => ("info", t.accent),
    }
}

pub fn phase(key: &str) -> &str {
    match key {
        "listing" | "list" => "读取目录",
        "checking" | "testing" => "检查完整性",
        "extracting" | "extract" | "decompressing" => "正在解压",
        "decoding" => "解码文件",
        "deep-inspect" => "识别压缩包",
        "deep-publish" => "保存深度解压结果",
        "comment" => "更新压缩包注释",
        "creating" | "compressing" | "create" => "正在压缩",
        "recycling" => "移入回收站",
        "publishing" | "publishing-files" => "写入结果",
        "preparing" | "queued" | "" => "准备中",
        "iso-staging" => "正在整理 ISO 源文件",
        "iso-image" => "正在生成 ISO 镜像",
        "iso-finalizing" => "正在保存 ISO 镜像",
        "preparing-extraction" => "准备解压",
        "preparing-publication" => "核对输出位置",
        "checksum" => "计算校验值",
        "benchmarking" => "测试 LZMA 性能",
        "file-split" | "splitting" => "分割文件",
        "file-combine" | "combining" => "合并文件",
        "copying" => "正在复制",
        "workspace-copy" => "复制当前文件",
        "workspace-check" => "复验写入的文件",
        "updating" => "更新压缩包",
        "recovering" => "正在恢复",
        REPAIR_PUBLISHING => "保存修复副本",
        "scanning" => "扫描文件",
        "exporting-streams" => "正在导出",
        "staging-files" => "写入临时文件",
        "cleaning-stage" => "清理临时文件",
        "staged-directory-metadata" | "output-directory-metadata" => "保存目录属性",
        "verifying" | "verifying-stage" | "verifying-files" => "正在校验",
        "running" => "处理中",
        "complete" => "正在收尾",
        _ => key,
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Progress, Tracker, bytes, current, current_percent, phase, quantities};
    use qzip_core::engine::{DeepProgress, ProgressWork};

    fn reading(done: u64, total: u64) -> Progress {
        Progress {
            phase: "decoding".into(),
            work: Some(ProgressWork {
                items_done: 3,
                items_total: 4,
                bytes_done: Some(done),
                bytes_total: Some(total),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn bytes_take_priority_and_estimates_expire_or_reset_with_a_new_scope() {
        let mut t = Tracker::default();
        let a = reading(100, 1000);
        let b = reading(200, 1000);
        t.observe(&Progress::default(), &a, 0, Duration::ZERO);
        assert_eq!(t.percent(), Some(10));
        assert!(t.estimate(&a, Duration::ZERO).is_none());
        t.observe(&a, &b, 0, Duration::from_secs(1));
        assert_eq!(t.estimate(&b, Duration::from_secs(1)), Some((100, 8)));
        assert_eq!(t.estimate(&b, Duration::from_millis(3500)), None);
        let mut inner = reading(32, 1000);
        inner.deep = Some(DeepProgress {
            archive: "child.zip".into(),
            depth: 2,
        });
        t.observe(&b, &inner, 0, Duration::from_secs(2));
        assert_eq!(t.percent(), Some(3));
        assert_eq!(t.estimate(&inner, Duration::from_secs(2)), None);
    }

    #[test]
    fn phase_is_monotone_but_does_not_claim_success_while_running() {
        let mut t = Tracker::default();
        let full = reading(u64::MAX, u64::MAX);
        t.observe(&Progress::default(), &full, 0, Duration::ZERO);
        assert_eq!(t.percent(), Some(99));
        let zero = reading(0, u64::MAX);
        t.observe(&full, &zero, 0, Duration::from_secs(1));
        assert_eq!(t.percent(), Some(99));
        t.observe(&zero, &zero, 1, Duration::from_secs(2));
        assert_eq!(t.percent(), Some(0));
        let files = reading(0, 0);
        t.observe(&zero, &files, 1, Duration::from_secs(3));
        assert_eq!(t.percent(), Some(75));
    }

    #[test]
    fn batch_and_workbench_use_the_same_bounded_progress_text() {
        let mut p = reading(100, 1000);
        p.deep = Some(DeepProgress {
            archive: "内层.zip".into(),
            depth: 2,
        });
        p.message = "文档\r\n1.txt".into();
        assert_eq!(
            current(&p).as_deref(),
            Some("第 2 层  ·  内层.zip  ·  文档��1.txt")
        );
        assert_eq!(
            quantities(&p),
            Some(format!("3 / 4 项    {} / {}", bytes(100), bytes(1000)))
        );
        p.phase = "listing".into();
        p.work = None;
        p.message = "Identifying archive directory".into();
        assert_eq!(current(&p).as_deref(), Some("第 2 层  ·  内层.zip"));
        p.deep = None;
        assert!(current(&p).is_none());
    }

    #[test]
    fn deep_progress_uses_engine_depth_and_shows_the_lineage_once() {
        let mut p = Progress {
            phase: "deep-inspect".into(),
            deep: Some(DeepProgress {
                archive: "root.zip".into(),
                depth: 1,
            }),
            message: "第 1 层 · root.zip".into(),
            ..Default::default()
        };
        assert_eq!(phase(&p.phase), "识别压缩包");
        assert_eq!(current(&p).as_deref(), Some("第 1 层 · root.zip"));
        p.phase = "decoding".into();
        p.message.clear();
        assert_eq!(current(&p).as_deref(), Some("第 1 层  ·  root.zip"));
        p.phase = "deep-inspect".into();
        p.deep = Some(DeepProgress {
            archive: "inner.zip".into(),
            depth: 2,
        });
        p.message = "第 2 层 · root.zip → inner.zip".into();
        assert_eq!(current(&p).as_deref(), Some(p.message.as_str()));
        assert_eq!(phase("deep-publish"), "保存深度解压结果");
        assert_eq!(phase("comment"), "更新压缩包注释");
    }

    #[test]
    fn translate_fixed_notices_without_changing_member_names_or_counts() {
        let mut p = Progress {
            phase: "decoding".into(),
            message: "Verifying all archive entries".into(),
            ..Default::default()
        };
        assert_eq!(current(&p).as_deref(), Some("正在校验压缩包内容"));
        p.work = reading(300, 1000).work;
        assert_eq!(current(&p).as_deref(), Some(p.message.as_str()));
        assert_eq!(current_percent(&p), Some(30));
        assert!(quantities(&p).unwrap().starts_with("3 / 4 项"));
        p.work = None;
        p.phase = "extracting".into();
        p.message = "Reading archive directory".into();
        assert_eq!(current(&p).as_deref(), Some(p.message.as_str()));
        p.phase = "listing".into();
        assert_eq!(current(&p).as_deref(), Some("正在读取压缩包目录"));
        p.message = "folder/Reading archive directory".into();
        assert_eq!(current(&p).as_deref(), Some(p.message.as_str()));
        assert_eq!(current_percent(&reading(10, 10)), Some(99));
    }

    #[test]
    fn unknown_or_non_progress_markers_do_not_fill_the_meter() {
        let mut t = Tracker::default();
        for phase in [
            "listing",
            "complete",
            "recycling",
            "iso-staging",
            "iso-image",
            "iso-finalizing",
        ] {
            let signal = Progress {
                phase: phase.into(),
                message: "Identifying archive directory".into(),
                percent: Some(100),
                ..Default::default()
            };
            assert_eq!(current_percent(&signal), None);
            t.observe(&Progress::default(), &signal, 0, Duration::ZERO);
            assert_eq!(t.percent(), None);
        }
    }
}
