//! Each native request captures the cache generation before leaving the UI
//! thread. Worker threads verify and pin every input part, even on cache hits.
//! The external viewer handoff retains the same pins through ShellExecute.
use super::*;
use qzip_core::engine::{JobControl, ReviewedInput};

fn message(reason: String) -> String {
    // The console echoes a banner and archive path before its diagnostic.
    // Inspect the diagnostic itself, not e.g. a file called "CRC Failed.txt".
    if let Some((_, log)) = reason
        .strip_prefix("stream decode/checksum failed (")
        .and_then(|s| s.split_once("):"))
    {
        if let Some(kind) = log
            .split(['\n', '\r'])
            .find_map(|line| line.trim().strip_prefix("ERROR: "))
            .map(|line| line.split_once(" : ").map_or(line, |pair| pair.0))
        {
            match kind {
                "CRC Failed" => {
                    return "文件未通过 CRC 校验，已停止预览。请检查压缩包是否完整。".into()
                }
                "Data Error" => return "文件数据有误，已停止预览。请检查压缩包是否完整。".into(),
                _ => {}
            }
        }
        if qzip_core::engine_password::password_error(&reason) {
            return "无法用此密码预览文件，请核对密码和压缩包是否完整。".into();
        }
    }
    match reason.as_str() {
        "preview exceeds 32 MiB limit" | "preview exceeds 33554432 byte limit" => {
            "此图片超过 32 MiB 预览限制，请解压后查看。".into()
        }
        "preview exceeds 2 MiB limit" | "preview exceeds 2097152 byte limit" => {
            "此文件超过 2 MiB，无法安全读取开头部分，请解压后查看。".into()
        }
        "preview exceeds size limit" => "此文件超过预览限制，请解压后查看。".into(),
        "preview checksum mismatch" | "ZIP preview size or CRC mismatch" => {
            "文件大小或 CRC 校验未通过，已停止预览。".into()
        }
        "preview size mismatch" => "预览大小与归档清单不一致。".into(),
        "preview entry not found" => "没有找到要预览的条目，请刷新后重试。".into(),
        "operation cancelled" => "预览已取消。".into(),
        "machine format policy changed or is unreadable; retry this operation" => {
            "无法确认当前系统格式策略，请重新打开预览。".into()
        }
        _ => reason,
    }
}

pub struct Reviewed {
    path: String,
    options: EngineOptions,
    epoch: u64,
}

impl Reviewed {
    /// Allocation only. Do not touch the filesystem on the caller's thread.
    pub fn new(path: String, options: EngineOptions) -> Self {
        Self {
            path,
            options,
            epoch: EPOCH.load(Ordering::SeqCst),
        }
    }

    pub fn cancel_flag(&mut self) -> std::sync::Arc<AtomicBool> {
        self.options
            .control
            .get_or_insert_with(JobControl::new)
            .cancelled
            .clone()
    }

    fn current(&self) -> Result<(), String> {
        if self.epoch == EPOCH.load(Ordering::SeqCst)
            && !self
                .options
                .control
                .as_ref()
                .is_some_and(|job| job.cancelled.load(Ordering::Acquire))
        {
            Ok(())
        } else {
            Err("预览已取消".to_owned())
        }
    }

    fn pin(&self) -> Result<ReviewedInput, String> {
        self.current()?;
        let control = self.options.control.clone().unwrap_or_default();
        let input = ReviewedInput::checked(
            Path::new(&self.path),
            self.options.reviewed_archive.as_deref(),
            &control,
        )?
        .ok_or("无法确认压缩包版本，请刷新后再预览。")?;
        self.current()?;
        Ok(input)
    }

    /// Revalidate already displayed text or image data after activation
    /// and before an explicit request to copy the read-only text.
    pub fn verify_policy(&self, expected: &str) -> Result<(), String> {
        let policy = qzip_core::machine_policy::scope();
        let _pin = self.pin()?;
        if policy.cache_token() != expected {
            return Err("系统格式策略已变更，请重新打开预览。".into());
        }
        self.current()?;
        policy.validate_output()
    }

    pub fn text(&self, name: &str, encoding: &str) -> Result<Preview, String> {
        let policy = qzip_core::machine_policy::scope();
        let _pin = self.pin()?;
        let preview = preview_inner(
            &self.path,
            name,
            &self.options,
            "text",
            Some(encoding),
            self.epoch,
        )
        .map_err(message)?;
        self.current()?;
        policy.validate_output()?;
        Ok(preview)
    }

    /// Empty batches validate already-decoded textures after a viewport or
    /// activation change. Previously cached content must still match the
    /// reviewed archive as well as the effective machine format policy.
    pub fn images(&self, names: &[String], purpose: ImageUse) -> Result<ImageBatch, String> {
        let policy = qzip_core::machine_policy::scope();
        let _pin = self.pin()?;
        let rows = if names.is_empty() && purpose != ImageUse::Preview {
            Vec::new()
        } else {
            native_images_at(&self.path, names, &self.options, purpose, self.epoch)
                .map_err(message)?
                .into_iter()
                .map(|result| result.map_err(message))
                .collect()
        };
        self.current()?;
        policy.validate_output()?;
        Ok(ImageBatch {
            rows,
            format_policy: policy.cache_token().to_owned(),
        })
    }

    pub fn open_original(&self, name: &str) -> Result<OpenedImage, String> {
        let _policy = qzip_core::machine_policy::scope();
        let _pin = self.pin()?;
        open_original_at(
            self.path.clone(),
            name.to_owned(),
            self.options.password.clone(),
            self.options.codepage,
            None,
            self.epoch,
        )
        .map_err(message)
    }
}

pub struct ImageBatch {
    pub format_policy: String,
    pub rows: Vec<Result<NativeImage, String>>,
}

/// Cancel before the next tab can queue work. Offload disposal of the old
/// cache without allowing a late cleanup to erase the next tab's data.
pub fn retire() -> impl FnOnce() + Send + 'static {
    let retired = EPOCH.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut active) = ACTIVE.try_lock() {
        if active.as_ref().is_some_and(|(epoch, _)| *epoch <= retired) {
            if let Some((_, control)) = active.take() {
                control.cancel();
            }
        }
    }
    move || {
        let Ok(mut slot) = CACHE.lock() else { return };
        if slot.as_ref().is_some_and(|cache| cache.epoch <= retired) {
            let old = slot.take();
            drop(slot);
            drop(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{stored_zip, CACHE_SCENARIO};
    use super::*;

    fn reviewed(path: &Path) -> Reviewed {
        let pin = ReviewedInput::capture(path, &JobControl::new()).unwrap();
        Reviewed::new(
            path.display().to_string(),
            EngineOptions {
                reviewed_archive: Some(pin.revision().to_owned()),
                ..Default::default()
            },
        )
    }

    #[test]
    fn unrecognized_reader_errors_preserve_the_original_diagnostic() {
        let report = |line: &str| format!("stream decode/checksum failed (2): NanaZip\r\n{line}\n");
        let summary = message(report("ERROR: CRC Failed : wrong password.txt"));
        assert!(summary.contains("CRC 校验") && !summary.contains("NanaZip"));
        assert!(message(report("ERROR: Data Error : CRC Failed.txt")).contains("数据有误"));
        assert!(message(report("ERROR: Wrong password : sample.txt")).contains("核对密码"));
        let unknown = report("ERROR: Unexpected end : CRC Failed.txt");
        assert_eq!(message(unknown.clone()), unknown);
        assert!(message("preview exceeds 32 MiB limit".into()).contains("32 MiB"));
        assert!(message("ZIP preview size or CRC mismatch".into()).contains("CRC"));
        assert_eq!(message("specific error 7".into()), "specific error 7");
    }

    #[test]
    fn minimize_shrinks_existing_cache_and_rejects_new_large_entries_until_restore() {
        let _scenario = CACHE_SCENARIO.lock().unwrap();
        set_window_minimized(false);
        let temp = tempfile::tempdir().unwrap();
        let zip = temp.path().join("plain.zip");
        stored_zip(&zip, b"plain");
        reviewed(&zip).text("member.txt", "auto").unwrap();
        let bytes = vec![0u8; MINIMIZED_CACHE_LIMIT + 1];
        let insert = || {
            let mut guard = CACHE.lock().unwrap();
            let cache = guard.as_mut().unwrap();
            cache_bytes(cache, "retained", &bytes, CACHE_LIMIT);
            cache.raw_bytes
        };
        assert!(insert() > MINIMIZED_CACHE_LIMIT);
        set_window_minimized(true);
        let deadline = Instant::now() + Duration::from_secs(3);
        while CACHE.lock().unwrap().as_ref().unwrap().raw_bytes > MINIMIZED_CACHE_LIMIT {
            assert!(
                Instant::now() < deadline,
                "minimize did not trim preview data"
            );
            std::thread::yield_now();
        }
        assert!(insert() <= MINIMIZED_CACHE_LIMIT);
        set_window_minimized(false);
        assert!(insert() > MINIMIZED_CACHE_LIMIT);
        retire()();
    }

    #[test]
    fn stale_selection_and_retired_requests_cannot_publish_or_evict_new_data() {
        let _scenario = CACHE_SCENARIO.lock().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("first.zip");
        let b = temp.path().join("second.zip");
        stored_zip(&a, b"first");
        stored_zip(&b, b"second");
        let first = reviewed(&a);
        let mut cancelled = reviewed(&a);
        cancelled.cancel_flag().store(true, Ordering::Release);
        assert!(cancelled.text("member.txt", "auto").is_err());
        assert!(first.verify_policy(&preview_policy_token()).is_ok());
        assert!(first.verify_policy("different-policy").is_err());
        assert_eq!(
            first.text("member.txt", "auto").unwrap().text.as_deref(),
            Some("first")
        );
        let other = Reviewed::new(b.display().to_string(), first.options.clone());
        assert!(other.text("member.txt", "auto").is_err());
        assert!(other.images(&[], ImageUse::Grid).is_err());
        let missing = Reviewed::new(a.display().to_string(), EngineOptions::default());
        assert!(missing.text("member.txt", "auto").is_err());
        let dispose = retire();
        assert!(first.text("member.txt", "auto").is_err());
        let second = reviewed(&b);
        assert_eq!(
            second.text("member.txt", "auto").unwrap().text.as_deref(),
            Some("second")
        );
        dispose();
        let cache = CACHE.lock().unwrap();
        let cache = cache.as_ref().unwrap();
        assert_eq!(cache.identity.path, b);
        assert_eq!(cache.epoch, second.epoch);
    }

    #[test]
    fn reviewed_grid_isolates_bad_entries_and_limits_pixels() {
        let _scenario = CACHE_SCENARIO.lock().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let good = temp.path().join("first.PNG");
        let bad = temp.path().join("second.jpeg");
        let archive = temp.path().join("gallery.zip");
        let mut image = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(704, 352)
            .write_to(&mut image, image::ImageFormat::Png)
            .unwrap();
        for path in [&good, &bad] {
            fs::write(path, image.get_ref()).unwrap();
        }
        let inputs = [good, bad].map(|p| p.display().to_string());
        qzip_core::zipfmt::create_zip(archive.to_str().unwrap(), &inputs, true).unwrap();
        let source = reviewed(&archive);
        let names = ["first.PNG".to_owned(), "second.jpeg".to_owned()];
        let batch = source.images(&names, ImageUse::DenseGrid).unwrap();
        assert_eq!(batch.format_policy, preview_policy_token());
        assert_eq!(
            batch.rows[0].as_ref().unwrap().frame.buffer().dimensions(),
            (176, 88)
        );
        assert!(batch.rows[1].is_err());
        assert!(source.images(&names, ImageUse::Preview).is_err());
        let large = source.images(&names[..1], ImageUse::Preview).unwrap();
        assert_eq!(
            large.rows[0].as_ref().unwrap().frame.buffer().dimensions(),
            (704, 352)
        );
        assert!(source.images(&[], ImageUse::Grid).unwrap().rows.is_empty());
        assert!(!image_name("JPG"));
        assert!(image_name("深色/照片.JpG"));
        retire()();
    }
}
