use super::*;

/// The previous frame may still belong to the right tab but a different
/// on-disk revision. Issuing a check never makes its content visible.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::app::forms) enum PreviewState {
    #[default]
    Visible,
    Covered,
    Checking,
}

impl PreviewState {
    pub(in crate::app::forms) fn hidden(self) -> bool {
        !matches!(self, Self::Visible)
    }
}

impl Form {
    fn cover(&mut self, minimized: bool, w: &mut Window) {
        if !matches!(self.kind, FormType::Preview) {
            return;
        }
        let loaded = self.values.contains_key("preview-policy");
        let decoding = self.busy && !self.writing && self.cancel_task.is_some() && !loaded;
        if !(loaded || minimized && decoding) {
            return;
        }
        if let Some(pane) = self.text_pane_mut() {
            // Keep the range, not pointer capture, across suspension.
            pane.end_drag();
        }
        if minimized {
            // Retain dimensions for the layout, not the GPU slot or RGBA.
            self.release_images(w);
        }
        if self.preview_state == PreviewState::Checking || minimized && decoding {
            // Durable commands own their generation until completion. Only
            // invalidate the background decoder or verification request.
            if let Some(stop) = self.cancel_task.take() {
                stop.store(true, Ordering::Release);
            }
            self.generation += 1;
            self.busy = false;
        }
        self.preview_state = PreviewState::Covered;
    }

    fn restore_photo(&mut self, photo: Photo) -> Result<(), String> {
        let slot = self.lines.iter_mut().find_map(|line| match &mut line.part {
            Part::Image(slot, width, height)
                if slot.is_none() && (*width, *height) == (photo.width, photo.height) =>
            {
                Some(slot)
            }
            _ => None,
        });
        *slot.ok_or("图片尺寸已变化，请刷新压缩包。")? = Some(photo.pixels);
        Ok(())
    }

    pub(super) fn expire(&mut self, error: String, w: &mut Window) {
        self.edited();
        self.clear_preview(w);
        self.kind = FormType::Message;
        self.lines.clear();
        self.rows.clear();
        self.images = None;
        self.fields.clear();
        self.values.clear();
        self.ticket = None;
        self.error = error;
        self.submit.clear();
        self.cancel = "关闭".into();
    }
}

impl Work {
    pub(in crate::app) fn expire_preview(&mut self, tab: u64, w: &mut Window) {
        let mut form = self.form.as_mut();
        while let Some(f) = form {
            if f.tab == Some(tab)
                && !f.writing
                && matches!(
                    f.kind,
                    FormType::Preview
                        | FormType::Maintenance("image-list")
                        | FormType::Tool("preview-extract")
                )
            {
                f.expire("压缩包已更新，请重新选择文件。".into(), w);
            }
            form = f.parent.as_deref_mut();
        }
    }

    pub(in crate::app) fn suspend_previews(&mut self, w: &mut Window) {
        let mut form = self.form.as_mut();
        while let Some(f) = form {
            f.cover(true, w);
            form = f.parent.as_deref_mut();
        }
    }

    pub(in crate::app) fn cover_preview(&mut self, w: &mut Window) {
        if let Some(f) = self.form.as_mut() {
            f.cover(false, w);
        }
    }

    /// Called before rendering. No task is submitted again until the first
    /// finishes, is superseded or is interrupted by another minimize.
    pub(in crate::app) fn resume_preview(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self
            .form
            .as_ref()
            .filter(|f| f.preview_state == PreviewState::Covered && !f.busy && !f.writing)
        else {
            return;
        };
        let Some(expected) = f.values.get("preview-policy").cloned() else {
            // Minimized while the first read was still in progress.
            if let Err(error) = self.load_preview(w, cx) {
                self.error(error, cx);
            }
            return;
        };
        let reload = f
            .lines
            .iter()
            .any(|line| matches!(line.part, Part::Image(None, ..)));
        let request = self.preview_request(cx);
        let f = self.form.as_mut().unwrap();
        let (mut reader, name) = match request {
            Ok(request) => request,
            Err(error) => {
                f.expire(error, w);
                return;
            }
        };
        f.generation += 1;
        let (id, generation) = (f.id, f.generation);
        f.preview_state = PreviewState::Checking;
        f.cancel_task = Some(reader.cancel_flag());
        let checked = cx.background_executor().spawn(async move {
            if !reload {
                reader.verify_policy(&expected)?;
                return Ok(None);
            }
            // The normal image reader pins the reviewed archive and checks
            // the policy before returning. Reject any changed policy token.
            let photo = read_photo(reader, name)?;
            if photo.policy != expected {
                return Err("系统格式策略已变更，请重新打开预览。".to_string());
            }
            Ok(Some(photo))
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = checked.await;
            let _ = this.update_in(cx, |v, w, cx| {
                if v.closing {
                    return;
                }
                let top = v.form.as_ref().is_some_and(|f| f.id == id);
                let Some(f) = v.form.as_mut().and_then(|f| f.find_mut(id)).filter(|f| {
                    f.generation == generation && f.preview_state == PreviewState::Checking
                }) else {
                    return;
                };
                f.cancel_task = None;
                if !top {
                    f.preview_state = PreviewState::Covered;
                    return;
                }
                match result.and_then(|photo| photo.map_or(Ok(()), |photo| f.restore_photo(photo)))
                {
                    Ok(()) => f.preview_state = PreviewState::Visible,
                    Err(error) => f.expire(error, w),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
