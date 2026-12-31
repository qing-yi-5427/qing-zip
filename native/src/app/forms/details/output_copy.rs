//! Copy an archive as ordinary files. The archive row owns its complete
//! volume list. A highlighted volume in the single-archive report is not a
//! request to put just that part on the clipboard.
use super::*;
use desktop::desktop::CreatedFiles;
use dispatch::creation::Series;
use std::sync::atomic::AtomicBool;

const UNAVAILABLE: &str = "当前结果缺少可核对的文件版本，请检查保存位置。";
const CHANGED: &str = "无法确认这些文件仍是刚创建的版本。未复制，请检查保存位置。";

pub(in crate::app::forms) struct CopyWatch(Arc<AtomicBool>);

impl Drop for CopyWatch {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl Form {
    pub(in crate::app::forms) fn stop_copying(&mut self) {
        if self.copying.take().is_some() {
            // Reselecting the same row must not revive an earlier request.
            self.generation += 1;
            self.busy = false;
        }
    }

    fn creation_index(&self, group: bool) -> Result<usize, String> {
        if group { self.index() } else { Ok(0) }
    }
}

/// One pending offer. On each retry the same sheet and row must still own
/// the same immutable receipt. Never hold a clipboard lock across an await.
struct Offer {
    form: u64,
    epoch: u64,
    job: u64,
    index: usize,
    series: Arc<Series>,
    generation: clipboard::Generation,
}

impl Offer {
    fn prepare(&self, cancel: Arc<AtomicBool>) -> Result<CreatedFiles, String> {
        let (proof, paths) = self.series.items[self.index]
            .copy_source()
            .ok_or(UNAVAILABLE)?;
        CreatedFiles::check_capacity(paths)?;
        let pins = proof.pin_for_copy(paths, cancel).map_err(|_| CHANGED)?;
        CreatedFiles::prepare(pins)
    }

    /// Ask for another attempt only when the system clipboard was busy
    /// before we opened it. Any change after opening is terminal.
    fn retry(
        &self,
        v: &mut Work,
        files: &Result<CreatedFiles, String>,
        attempts_left: usize,
        cx: &mut Context<Work>,
    ) -> bool {
        if v.closing
            || !v.form.as_ref().is_some_and(|f| {
                f.id == self.form && f.generation == self.epoch && f.copying.is_some()
            })
        {
            return false;
        }
        let owned = self.generation.current(cx)
            && v.form.as_ref().is_some_and(|f| {
                f.displays_job(self.job)
                    && f.creation_index(self.series.items.len() > 1) == Ok(self.index)
            })
            && v.job(self.job)
                .and_then(|job| job.creation.as_ref())
                .is_some_and(|c| Arc::ptr_eq(&c.series, &self.series));
        let result = if owned {
            match files {
                Ok(files) => self.generation.try_publish_created(files, v.hwnd, cx),
                Err(e) => Err(e.clone()),
            }
        } else {
            Err("复制请求已更改。".into())
        };
        if matches!(result, Ok(false)) && attempts_left > 0 {
            return true;
        }
        if let Some(f) = v.form.as_mut() {
            f.stop_copying();
        }
        if owned {
            match result {
                Ok(true) => v.announce_form("已复制文件", cx),
                Ok(false) => v.error("剪贴板正在被其他程序使用，请稍后重试。", cx),
                Err(message) => v.error(message, cx),
            }
        }
        cx.notify();
        false
    }
}

impl Work {
    pub(in crate::app::forms) fn creation_shortcut(
        &self,
        f: &Form,
        action: &Action,
        name: &str,
    ) -> (String, Option<Key>) {
        let Action::Dialog(key @ ("copy-created" | "check-created" | "job-open")) = action else {
            return (name.to_owned(), None);
        };
        let Some(creation) = f
            .data
            .as_u64()
            .and_then(|id| self.job(id))
            .and_then(|j| j.creation.as_ref())
        else {
            return (name.to_owned(), None);
        };
        let item = f
            .creation_index(creation.group())
            .ok()
            .and_then(|i| creation.series.items.get(i));
        if *key == "copy-created" {
            let count = item
                .and_then(|i| i.copy_source())
                .map_or(0, |(_, p)| p.len());
            let label = if count > 1 {
                format!("复制全部 {count} 卷")
            } else {
                name.to_owned()
            };
            (label, (count == 0 || f.copying.is_some()).then_some(*key))
        } else {
            let available = item
                .and_then(|i| i.receipt())
                .and_then(|r| r.openable())
                .is_some();
            (name.to_owned(), (!available).then_some(*key))
        }
    }

    pub(super) fn copy_created(
        &mut self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let form = self
            .form
            .as_ref()
            .filter(|f| f.displays_job(id))
            .ok_or("请重新打开任务详情。")?;
        if form.busy {
            return Ok(());
        }
        let job = self.job(id).filter(|j| !j.running()).ok_or(UNAVAILABLE)?;
        let creation = job.creation.as_ref().ok_or(UNAVAILABLE)?;
        let index = form.creation_index(creation.group())?;
        let series = creation.series.clone();
        series
            .items
            .get(index)
            .and_then(|i| i.copy_source())
            .ok_or(UNAVAILABLE)?;

        let cancelled = Arc::new(AtomicBool::new(false));
        let generation = clipboard::reserve_with_check(self.hwnd, Arc::downgrade(&cancelled), cx)?;
        let f = self.form.as_mut().ok_or("任务面板已关闭。")?;
        f.copying = Some(CopyWatch(cancelled.clone()));
        f.generation += 1;
        f.error.clear();
        f.busy = true;
        let offer = Offer {
            form: f.id,
            epoch: f.generation,
            job: id,
            index,
            series,
            generation,
        };
        self.clear_form_notice(offer.form);
        // A check can span multiple paints. Its button drops out of the
        // tab order until completion, so move keyboard input back to the
        // owning sheet before that focus handle disappears.
        w.focus(&self.root);
        cx.notify();
        let executor = cx.background_executor().clone();
        let task = executor.spawn(async move {
            let files = offer.prepare(cancelled);
            (offer, files)
        });
        cx.spawn_in(w, async move |this, cx| {
            let (offer, files) = task.await;
            for remaining in (0..20).rev() {
                if !this
                    .update_in(cx, |v, _, cx| offer.retry(v, &files, remaining, cx))
                    .unwrap_or(false)
                {
                    break;
                }
                Timer::after(Duration::from_millis(10)).await;
            }
            // Closing the window or changing rows can also abandon a large
            // list of volume pins. Release all of them off the UI thread.
            executor.spawn(async move { drop((offer, files)) }).detach();
        })
        .detach();
        Ok(())
    }
}
