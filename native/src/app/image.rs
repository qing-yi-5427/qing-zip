//! Coalesce GPUI's measurement rows and actual viewport, then queue one
//! bounded batch. Only the most recent request can publish GPU resources.
use super::*;
use desktop::preview::{self, ImageUse, NativeImage};
use std::ops::Range;
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsIconic};
mod cache;

pub(crate) use desktop::preview::image_name as is_image;

pub(super) fn texture(mut image: NativeImage) -> Arc<RenderImage> {
    // GPUI on Windows expects BGRA. Do this once on the decode worker.
    for pixel in image.frame.buffer_mut().as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new([image.frame]))
}

const BATCH: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
struct View {
    target: navigation::Target,
    first: usize,
    end: usize,
    pixels: usize,
    cursor: Option<usize>,
}

#[derive(Default)]
pub(super) struct Gallery {
    owner: Option<(u64, u64)>,
    overlay: Option<u64>,
    enabled: bool,
    minimized: bool,
    active: bool,
    epoch: u64,
    measured: Option<View>,
    accepted: Option<View>,
    scheduled: bool,
    visible: Vec<String>,
    purpose: Option<ImageUse>,
    cache: cache::Cache,
    verify: bool,
    pending: bool,
    cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    failure: Option<String>,
}

impl Gallery {
    fn interrupt(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if let Some(stop) = self.cancel.take() {
            stop.store(true, Ordering::Release);
        }
    }
    fn recheck(&mut self) {
        self.interrupt();
        // A child dialog can outlive the archive revision. Keep the bytes
        // for reuse, but no previously painted tile may show through the
        // overlay or its dismissal until the owner is verified again.
        self.cache.hide();
        self.measured = None;
        self.accepted = None;
        self.failure = None;
        self.verify = true;
    }
    fn clear(&mut self, w: &mut Window) {
        self.recheck();
        self.visible.clear();
        self.cache.clear(|image| {
            let _ = w.drop_image(image);
        });
    }
    pub fn get(&self, name: &str) -> Option<Arc<RenderImage>> {
        self.cache.painted(name)?.as_ref().ok().cloned()
    }
    pub fn error(&self, name: &str) -> Option<&str> {
        if let Some(error) = self.failure.as_deref() {
            return self.visible.iter().any(|n| n == name).then_some(error);
        }
        self.cache.painted(name)?.as_ref().err().map(String::as_str)
    }
    fn missing(&self) -> Vec<String> {
        self.visible
            .iter()
            .filter(|n| !self.cache.contains(n))
            .take(BATCH)
            .cloned()
            .collect()
    }
    fn wanted(&self) -> bool {
        self.enabled
            && !self.pending
            && self.failure.is_none()
            && self.accepted.is_some()
            && !self.visible.is_empty()
            && (self.verify || self.visible.iter().any(|n| !self.cache.contains(n)))
    }
}

fn visible_names(tab: &Tab, view: View) -> (Vec<String>, ImageUse) {
    let b = tab.browser();
    let rows = view.first..view.end.min(b.len());
    // An unusually large monitor can display more tiles than the budget.
    // Always include the keyboard cursor if it is on screen.
    let focus = view
        .cursor
        .filter(|i| rows.len() > cache::LIMIT && rows.contains(i));
    let mut visible = focus
        .into_iter()
        .chain(rows.filter(|i| Some(*i) != focus))
        .filter_map(|i| b.row(i))
        .filter(|r| !r.is_dir && (!r.encrypted || tab.password.is_some()) && is_image(r.leaf))
        .take(cache::LIMIT)
        .map(|r| r.name.to_owned())
        .collect();
    let cursor = view.cursor.and_then(|i| b.row(i)).map(|row| row.name);
    let purpose = cache::fit(&mut visible, view.pixels as f32, cursor);
    (visible, purpose)
}

struct Batch {
    policy: String,
    rows: Vec<(String, cache::Tile)>,
}

impl Batch {
    fn read(
        reader: preview::Reviewed,
        names: Vec<String>,
        purpose: ImageUse,
    ) -> Result<Self, String> {
        let batch = reader.images(&names, purpose)?;
        if names.len() != batch.rows.len() {
            return Err("返回的缩略图数量与请求不一致。".into());
        }
        let rows = names
            .into_iter()
            .zip(batch.rows)
            .map(|(name, row)| {
                let tile = row
                    .map(texture)
                    .map_err(|error| error.chars().take(240).collect());
                (name, tile)
            })
            .collect();
        Ok(Self {
            policy: batch.format_policy,
            rows,
        })
    }
}

impl Work {
    /// A read pin could otherwise prevent a requested replacement or
    /// recycling of this same source. This is a scheduling hint only.
    /// ReviewedInput still verifies the actual files on the worker.
    pub(super) fn preview_busy(&self, path: &str) -> bool {
        self.jobs.iter().any(|job| {
            job.running()
                && (job.path.eq_ignore_ascii_case(path)
                    || qing_model::workspace::same_directory(&job.path, path))
        })
    }

    pub(super) fn window_visibility(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.shell {
            return;
        }
        let minimized = unsafe { IsIconic(HWND(self.hwnd as _)).as_bool() };
        let active = w.is_window_active();
        let resumed = !minimized && (self.gallery.minimized || active && !self.gallery.active);
        self.gallery.active = active;
        if minimized != self.gallery.minimized {
            self.gallery.minimized = minimized;
            preview::set_window_minimized(minimized);
            if minimized {
                self.gallery.clear(w);
                self.suspend_previews(w);
            }
            cx.notify();
        }
        if resumed {
            self.gallery.recheck();
            self.cover_preview(w);
            cx.notify();
        }
    }

    pub(super) fn gallery_context(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let tab = self.tab().filter(|t| {
            self.browsing()
                && !t.stale
                && t.data
                    .listing
                    .archive_revision
                    .as_ref()
                    .is_some_and(|r| !r.is_empty())
        });
        let owner = tab.map(|t| (t.id, t.listing_epoch));
        let enabled = !self.gallery.minimized
            && !self.hidden_for_tools
            && tab.is_some_and(|t| t.icons && !self.preview_busy(&t.path));
        let changed = owner != self.gallery.owner;
        if changed {
            if let Some((id, _)) = self.gallery.owner {
                let dispose = preview::retire();
                self.expire_preview(id, w);
                cx.background_executor()
                    .spawn(async move {
                        dispose();
                    })
                    .detach();
            }
            self.gallery.owner = owner;
        }
        if changed || enabled != self.gallery.enabled {
            self.gallery.clear(w);
            self.gallery.enabled = enabled;
        }
        let overlay = self.form.as_ref().map(|f| f.id);
        if self.gallery.overlay != overlay {
            self.gallery.overlay = overlay;
            self.gallery.recheck();
            self.cover_preview(w);
        }
        if self.gallery.minimized {
            // A read started before WM_SIZE can complete while minimized.
            self.suspend_previews(w);
        } else {
            self.resume_preview(w, cx);
        }
        if overlay.is_some() {
            // A modal viewer has priority. Resume after it closes, with
            // another source check before reusing offscreen thumbnails.
            self.gallery.accepted = None;
        }
    }

    pub(super) fn gallery_range(
        &mut self,
        range: Range<usize>,
        columns: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.gallery.enabled || self.form.is_some() {
            return;
        }
        let Some(tab) = self
            .tab()
            .filter(|t| !t.pending && t.browser().check_paths().is_ok())
        else {
            return;
        };
        self.gallery.measured = Some(View {
            target: tab.target(),
            cursor: tab.browser().cursor(),
            first: range.start.saturating_mul(columns),
            end: range.end.saturating_mul(columns),
            pixels: ((tab.icon_size as f32 * 0.63).min(161.) * w.scale_factor()).ceil() as usize,
        });
        if self.gallery.scheduled {
            return;
        }
        self.gallery.scheduled = true;
        // uniform_list also asks twice for row zero. Commit only the last
        // request after layout, with no allocations per measurement row.
        cx.defer_in(w, |v, w, cx| {
            v.gallery.scheduled = false;
            v.accept_view(w, cx);
        });
    }

    fn accept_view(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.gallery.measured.take() else {
            return;
        };
        if self.closing
            || !self.gallery.enabled
            || self.gallery.accepted == Some(view)
            || !view.target.current(self)
        {
            return;
        }
        let Some(tab) = self.tab() else { return };
        let (visible, purpose) = visible_names(tab, view);
        let mode_changed = self.gallery.purpose != Some(purpose);
        if mode_changed {
            self.gallery.clear(w);
            self.gallery.purpose = Some(purpose);
        }
        let changed = self.gallery.accepted.is_none() || self.gallery.visible != visible;
        self.gallery.accepted = Some(view);
        if !changed {
            self.queue_batch(w, cx);
            return;
        }
        self.gallery.interrupt();
        self.gallery.visible = visible;
        self.gallery.verify = true;
        self.gallery.failure = None;
        if self.gallery.visible.is_empty() {
            self.gallery.cache.hide();
            return;
        }
        self.queue_batch(w, cx);
    }

    fn queue_batch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.form.is_some() || !self.gallery.wanted() {
            return;
        }
        self.gallery.pending = true;
        cx.spawn_in(w, async move |this, cx| {
            Timer::after(Duration::from_millis(24)).await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.gallery.pending = false;
                v.decode_visible(w, cx);
            });
        })
        .detach();
    }

    fn decode_visible(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.form.is_some() || !self.gallery.wanted() {
            return;
        }
        let Some(tab) = self
            .tab()
            .filter(|t| self.browsing() && t.icons && !self.preview_busy(&t.path))
        else {
            return;
        };
        let Ok(options) = tab.review() else { return };
        let mut reader = preview::Reviewed::new(tab.path.clone(), options);
        let names = self.gallery.missing();
        let Some(purpose) = self.gallery.purpose else {
            return;
        };
        let epoch = self.gallery.epoch;
        self.gallery.cancel = Some(reader.cancel_flag());
        self.gallery.pending = true;
        let job = cx
            .background_executor()
            .spawn(async move { Batch::read(reader, names, purpose) });
        cx.spawn_in(w, async move |this, cx| {
            let response = job.await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.gallery.pending = false;
                v.gallery.cancel = None;
                if v.closing || v.form.is_some() {
                    return;
                }
                if epoch != v.gallery.epoch {
                    v.queue_batch(w, cx);
                    return;
                }
                v.gallery.verify = false;
                let published = response.and_then(|batch| {
                    v.gallery.cache.publish(
                        batch.policy,
                        &v.gallery.visible,
                        batch.rows,
                        |texture| {
                            let _ = w.drop_image(texture);
                        },
                    )
                });
                if let Err(reason) = published {
                    v.gallery.cache.clear(|texture| {
                        let _ = w.drop_image(texture);
                    });
                    v.gallery.failure = Some(reason.chars().take(240).collect());
                }
                cx.notify();
                v.decode_visible(w, cx);
            });
        })
        .detach();
    }
}
