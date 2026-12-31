use super::*;
use desktop::preview;
mod credentials;
mod extraction;
mod lifecycle;
mod sequence;
mod text;

use credentials::PreviewInput;
pub(in crate::app::forms) use lifecycle::PreviewState;
pub(super) use sequence::Member;
pub(in crate::app::forms) use sequence::Sequence;
pub(in crate::app::forms) use text::TextPane;
use text::TextView;

struct Photo {
    pixels: Arc<RenderImage>,
    width: u32,
    height: u32,
    policy: String,
}

fn same_source(preview: &Request, path: &str, current: &EngineOptions) -> bool {
    preview.operation == "preview"
        && preview.path == path
        && current
            .reviewed_archive
            .as_ref()
            .is_some_and(|rev| !rev.is_empty())
        && current.reviewed_archive == preview.options.reviewed_archive
        && current.codepage == preview.options.codepage
}

fn read_photo(reader: preview::Reviewed, name: String) -> Result<Photo, String> {
    let batch = reader.images(&[name], preview::ImageUse::Preview)?;
    let decoded = batch.rows.into_iter().next().ok_or("未返回预览图片。")??;
    Ok(Photo {
        width: decoded.original_width,
        height: decoded.original_height,
        pixels: crate::app::image::texture(decoded),
        policy: batch.format_policy,
    })
}

impl Form {
    pub(in crate::app::forms) fn clear_preview(&mut self, w: &mut Window) {
        if let Some(stop) = self.cancel_task.take() {
            stop.store(true, Ordering::Release);
        }
        self.preview_state = PreviewState::Visible;
        self.values.remove("preview-policy");
        let base = self.get("preview-base").parse().unwrap_or(0);
        self.release_images(w);
        self.lines.truncate(base);
        self.sources_scroll = Default::default();
    }
}

impl Work {
    fn allow_preview(&self, path: &str) -> Result<(), String> {
        if self.preview_busy(path) {
            return Err("此压缩包有任务正在运行，请等待任务结束后再预览。".into());
        }
        Ok(())
    }

    fn preview_owner(&self) -> Result<(&Form, &Tab), String> {
        let f = self.form.as_ref().ok_or("预览已关闭。")?;
        Ok((f, self.preview_tab(f)?))
    }

    fn preview_tab(&self, f: &Form) -> Result<&Tab, String> {
        let r = &f.ticket.as_ref().ok_or("预览已失效。")?.request;
        let tab = self.tab().ok_or("压缩包已关闭。")?;
        if Some(tab.id) != f.tab || !same_source(r, &tab.path, &tab.review()?) {
            return Err("归档已更新，请重新选择。".into());
        }
        self.allow_preview(&tab.path)?;
        Ok(tab)
    }

    fn replace_preview(
        &mut self,
        entry: Member,
        images: Option<Sequence>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (f, _) = self.preview_owner()?;
        let input = if matches!(f.kind, FormType::Maintenance("image-list")) {
            PreviewInput::Initial
        } else {
            f.next_image_input(entry.encrypted, cx)
        };
        let mut old = self.form.take().unwrap();
        old.clear_preview(w);
        self.form = old.parent.take().map(|f| *f);
        self.start_preview(entry, false, input, images, w, cx)
    }

    pub(super) fn show_preview(
        &mut self,
        entry: Member,
        original: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.start_preview(entry, original, PreviewInput::Initial, None, w, cx)
    }

    fn start_preview(
        &mut self,
        entry: Member,
        original: bool,
        input: PreviewInput,
        images: Option<Sequence>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut r = self.reviewed("preview")?;
        self.allow_preview(&r.path)?;
        let mut f = self.form(FormType::Preview, caption(leaf(&entry.name)), "解压此项");
        f.cancel = "返回列表".into();
        f.images = images;
        let image = is_image(&entry.name);
        let text = preview::text_name(&entry.name);
        let password = if entry.encrypted {
            input.for_member(r.options.password.take())
        } else {
            String::new()
        };
        let prompt = entry.encrypted && password.is_empty();
        let external = original && image && !prompt;
        f.width = 760.;
        f.add(Part::PreviewMetadata(entry.details()));
        r.name = entry.name;
        f.ticket = Some(Box::new(r.into()));
        if image {
            f.shortcuts([
                (Action::Dialog("preview-prev"), "上一张", "left"),
                (Action::Dialog("preview-next"), "下一张", "right"),
                (Action::Dialog("original"), "打开原图", "pop"),
            ]);
            if external && !isolated() && !entry.encrypted {
                f.button(Action::Dialog("preview-reload"), "在此预览", "eye");
            }
        } else if text {
            f.choice(
                "encoding",
                "文本编码",
                options(&[
                    ("auto", "自动识别"),
                    ("utf-8", "UTF-8"),
                    ("gbk", "简体中文 GBK"),
                    ("utf-16le", "UTF-16 LE"),
                    ("utf-16be", "UTF-16 BE"),
                    ("windows-1252", "Windows-1252"),
                ]),
                "auto",
            );
        } else {
            f.text("此文件暂不支持内嵌预览，可解压后打开。");
        }
        if entry.encrypted {
            f.password(password, false, cx);
            if image || text {
                f.button(Action::Dialog("preview-reload"), "使用密码预览", "eye");
            }
            if prompt {
                f.focus = Some("password");
            }
        }
        if external && isolated() {
            f.note("隔离模式未调用外部查看器，改用内嵌预览。");
        }
        f.values.insert("preview-base", f.lines.len().to_string());
        self.show(f, w, cx);
        if prompt || (!image && !text) {
            return Ok(());
        }
        if external && !isolated() {
            return self.open_original(true, w, cx);
        }
        self.load_preview(w, cx)
    }

    fn preview_request(&self, cx: &App) -> Result<(preview::Reviewed, String), String> {
        let (f, _) = self.preview_owner()?;
        let request = &f.ticket.as_ref().ok_or("预览已失效。")?.request;
        let mut options = request.options.clone();
        if f.fields.contains_key("password") {
            options.password = Some(f.credential(cx).ok_or("请先输入密码。")?);
        }
        Ok((
            preview::Reviewed::new(request.path.clone(), options),
            request.name.clone(),
        ))
    }

    pub(in crate::app::forms) fn load_preview(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_mut().ok_or("预览已关闭。")?;
        f.clear_preview(w);
        let encoding = f.get("encoding").to_owned();
        let columns = ((self.width.min(f.width) - 106.) / 8.2).max(24.) as usize;
        let (mut reader, name) = self.preview_request(cx)?;
        self.form.as_mut().unwrap().cancel_task = Some(reader.cancel_flag());
        if is_image(&name) {
            self.dialog_task(
                w,
                cx,
                move || read_photo(reader, name),
                |v, photo, _, _| {
                    let f = v.form.as_mut().unwrap();
                    f.values.insert("preview-policy", photo.policy);
                    f.add(Part::Image(Some(photo.pixels), photo.width, photo.height));
                    f.note(format!("{} × {} 像素", photo.width, photo.height));
                },
            );
            return Ok(());
        }
        self.dialog_task(
            w,
            cx,
            move || {
                let p = reader.text(&name, &encoding)?;
                let text = p.text.ok_or("未返回预览文本。")?;
                let view = TextView::new(text, columns);
                Ok((
                    p.encoding.unwrap_or_default(),
                    p.truncated,
                    Arc::new(view),
                    p.format_policy,
                ))
            },
            |v, (encoding, truncated, view, policy), _, cx| {
                let f = v.form.as_mut().unwrap();
                f.values.insert("preview-policy", policy);
                let status = if truncated {
                    "仅显示开头部分"
                } else {
                    "只读预览"
                };
                f.note(format!("{encoding}    ·    {status}"));
                f.add(Part::TextPreview(TextPane::new(view, cx)));
            },
        );
        Ok(())
    }

    fn open_original(
        &mut self,
        dismiss: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if isolated() {
            return Err("隔离模式未调用外部查看器。".into());
        }
        let (reader, name) = self.preview_request(cx)?;
        self.commit_dialog(
            w,
            cx,
            move || reader.open_original(&name).map(|_| ()),
            move |v, _, w, cx| {
                if dismiss {
                    v.dismiss(w, cx);
                }
                v.notify("已用系统默认看图程序打开原始图片。", cx);
            },
        );
        Ok(())
    }

    pub(super) fn change_image(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.form.as_ref().is_some_and(|f| f.preview_state.hidden()) {
            return Ok(());
        }
        match key {
            "preview-reload" => self.load_preview(w, cx),
            "preview-text" => {
                let (f, _) = self.preview_owner()?;
                if let Some(pane) = f.text_pane().filter(|_| !f.busy) {
                    w.focus(&pane.focus);
                    cx.notify();
                }
                Ok(())
            }
            "copy-preview" => self.copy_preview(w, cx),
            "original" => self.open_original(false, w, cx),
            "preview-prev" | "preview-next" => {
                let (f, _) = self.preview_owner()?;
                let r = &f.ticket.as_ref().ok_or("预览已失效。")?.request;
                self.adjacent_image(r.name.clone(), key == "preview-prev", w, cx)
            }
            _ => Err("预览操作不可用。".into()),
        }
    }

    pub(crate) fn preview_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(f) = self
            .form
            .as_ref()
            .filter(|f| matches!(f.kind, FormType::Preview))
        else {
            return false;
        };
        if f.preview_state.hidden() {
            return false;
        }
        if matches!(key, "left" | "right")
            && f.ticket
                .as_ref()
                .is_some_and(|ticket| is_image(&ticket.request.name))
        {
            let key = if key == "left" {
                "preview-prev"
            } else {
                "preview-next"
            };
            self.act(Action::Dialog(key), w, cx);
            return true;
        }
        let Some(pane) = f.text_pane() else {
            return false;
        };
        let last = pane.view.len().saturating_sub(1);
        let scroll = &f.sources_scroll;
        let top = -f32::from(scroll.0.borrow().base_handle.offset().y);
        let first = (top / 22.).round() as usize;
        let page = navigation::page(scroll, 22.).saturating_sub(1).max(1);
        let next = match key {
            "up" => first.saturating_sub(1),
            "down" => (first + 1).min(last),
            "home" => 0,
            "end" => last,
            "pageup" => first.saturating_sub(page),
            "pagedown" => (first + page).min(last),
            _ => return false,
        };
        scroll.scroll_to_item_strict(next, ScrollStrategy::Top);
        cx.notify();
        true
    }
}
