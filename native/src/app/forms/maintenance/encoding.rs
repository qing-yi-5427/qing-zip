//! Charset candidates and reviewed names stay local to the owning archive.
use super::*;
use crate::app::file_label::display_name;
use accesskit::Role;

impl Form {
    pub(in crate::app::forms) fn unreviewed_codepage(&self) -> bool {
        matches!(self.kind, FormType::Maintenance("codepage"))
            && (self.busy
                || self.get("checked").is_empty()
                || self.get("checked") != self.get("codepage"))
    }

    pub(in crate::app::forms) fn name_display(
        &self,
        value: &str,
        width: f32,
        w: &Window,
    ) -> SharedString {
        // Body padding, row padding, ordinal, gap and the overlay scrollbar.
        let padding = if width < 500. { 16. } else { 24. };
        let available = px((width - 2. * padding - 18. - 22. - 10. - 10.).max(1.));
        display_name(value, available, w)
    }

    pub(in crate::app::forms) fn table_row_height(&self) -> f32 {
        if matches!(
            self.kind,
            FormType::Maintenance("codepage") | FormType::Folders(_)
        ) {
            34.
        } else {
            46.
        }
    }
}

// Make invisible formatting marks visible when comparing interpretations.
// Keep joiners used by scripts and emoji intact. Never rewrite the archive.
fn preview_name(raw: &str) -> String {
    caption(raw).replace(
        |c: char| {
            matches!(
                c,
                '\u{00ad}'
                    | '\u{061c}'
                    | '\u{200b}'
                    | '\u{200e}'
                    | '\u{200f}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{2060}'..='\u{2064}' | '\u{feff}'
            )
        },
        "�",
    )
}

impl Work {
    pub(in crate::app::forms) fn codepage_row(
        &self,
        f: &Form,
        i: usize,
        width: f32,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.t;
        let selected = f.selected == Some(i);
        let color = if selected { t.accent } else { t.ink };
        let line = row()
            .id(("codepage-name", i))
            .relative()
            .w_full()
            .h(px(f.table_row_height()))
            .px(px(9.))
            .gap(px(10.))
            .rounded(px(5.));
        let Some((name, value)) = f.table_row(i) else {
            return line;
        };
        let value = value.as_ref();
        let display = f.name_display(value, width, w);
        line.cursor_pointer()
            .when(selected, |el| el.bg(t.tint))
            .when(!selected, |el| el.hover(move |s| s.bg(t.surface)))
            .child(sub(format!("{:02}", i + 1), t).w(px(22.)).flex_none())
            .child(
                fixed_text(display, color)
                    .relative()
                    .flex_1()
                    .child(self.ax.text_in(f.id, value.to_owned(), Role::Label)),
            )
            .child(self.ax.target_in(
                f.id,
                name.into_owned(),
                Action::Inspect(i),
                selected,
                Role::ListBoxOption,
            ))
            .on_click(cx.listener(move |v, _, w, cx| v.act(Action::Inspect(i), w, cx)))
    }

    pub(super) fn choose_codepage(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or("请先打开压缩包。")?;
        let pages = name_encodings("自动识别");
        let revision = tab
            .review()?
            .reviewed_archive
            .ok_or("请刷新压缩包后再试。")?;
        let epoch = tab.listing_epoch;
        let entries = tab.data.listing.entries.clone();
        let selected = tab
            .codepage
            .map(|n| n.to_string())
            .unwrap_or_else(|| "auto".into());
        let examples = tab
            .data
            .listing
            .details
            .encodings
            .iter()
            .take(3)
            .map(|p| (p.codepage.to_string(), preview_name(&p.preview)))
            .filter(|(code, _)| pages.iter().any(|(id, _)| id == code))
            .collect::<Vec<_>>();
        let mut f = self.form(FormType::Maintenance("codepage"), "文件名编码", "应用");
        f.values.insert("name-revision", revision);
        f.values.insert("name-epoch", epoch.to_string());
        f.choice("codepage", "仅当前压缩包", pages, selected);
        for (code, sample) in examples {
            let label = format!("CP {code}    {sample}");
            f.button(Action::Choice("codepage", code), label, "");
        }
        f.section("名称预览");
        f.table(vec![]);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        f.cancel_task = Some(stop.clone());
        self.show(f, w, cx);
        // The initial examples describe the listing already on screen. An
        // all-ASCII archive still requires a full scan, so keep it off the UI.
        self.dialog_task(
            w,
            cx,
            move || desktop::archive_name_examples(&entries, &stop),
            |v, names, _, cx| v.accept_names(names, cx),
        );
        Ok(())
    }

    fn name_source(&self) -> Result<(&Tab, EngineOptions), String> {
        let f = self.form.as_ref().ok_or("窗口已关闭。")?;
        let tab = self.tab().ok_or("压缩包已关闭。")?;
        let options = tab.review()?;
        if !matches!(f.kind, FormType::Maintenance("codepage"))
            || f.tab != Some(tab.id)
            || f.get("name-epoch").parse::<u64>() != Ok(tab.listing_epoch)
            || options.reviewed_archive.as_deref() != Some(f.get("name-revision"))
        {
            return Err("压缩包已更新，请重新选择文件名编码。".into());
        }
        Ok((tab, options))
    }

    fn accept_names(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        if let Err(error) = self.name_source() {
            self.error(error, cx);
            return;
        }
        let f = self.form.as_mut().unwrap();
        f.cancel_task = None;
        f.values.insert("checked", f.get("codepage").to_string());
        f.rows = names
            .into_iter()
            .enumerate()
            .map(|(i, s)| (format!("条目 {}", i + 1), preview_name(&s)))
            .collect();
    }

    pub(in crate::app::forms) fn preview_names(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_mut().ok_or("窗口已关闭。")?;
        // Revoke the previous sample before validating the next request.
        // A stale tab or a paused listing must never leave Apply authorized.
        if let Some(stop) = f.cancel_task.take() {
            stop.store(true, Ordering::Release);
        }
        f.rows.clear();
        f.selected = None;
        f.sources_scroll = UniformListScrollHandle::new();
        f.values.remove("checked");
        let codepage = page_number(f.get("codepage"));
        let (tab, mut options) = self.name_source()?;
        let path = tab.path.clone();
        let control = qzip_core::engine::JobControl::new();
        self.form.as_mut().unwrap().cancel_task = Some(control.cancelled.clone());
        options.control = Some(control);
        options.codepage = codepage;
        self.dialog_task(
            w,
            cx,
            move || desktop::preview_archive_names(path, options),
            |v, names, _, cx| v.accept_names(names, cx),
        );
        Ok(())
    }

    pub(super) fn apply_codepage(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or("窗口已关闭。")?;
        if f.unreviewed_codepage() {
            return Err("请等待名称预览成功后再应用。".into());
        }
        let codepage = page_number(f.get("codepage"));
        let (tab, options) = self.name_source()?;
        let id = tab.id;
        self.done(w, cx);
        self.refresh_revision(id, codepage, options.reviewed_archive, w, cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::preview_name;

    #[test]
    fn samples_prefer_non_ascii_preserve_order_and_stop_after_eight() {
        use qzip_core::engine::Entry;
        use std::sync::atomic::{AtomicBool, Ordering};

        let cancelled = AtomicBool::new(false);
        let build = |name: String| Entry {
            name,
            size: 0,
            size_known: true,
            packed_size: 0,
            is_dir: false,
            crc: String::new(),
            encrypted: false,
            modified: String::new(),
            created: String::new(),
            accessed: String::new(),
            method: String::new(),
            comment: String::new(),
            attributes: String::new(),
        };
        let mut entries: Vec<_> = (0..512).map(|i| build(format!("{i}.txt"))).collect();
        let sample = |items: &[Entry]| qing_desktop::archive_name_examples(items, &cancelled);
        let plain = sample(&entries).unwrap();
        assert_eq!(plain.len(), 8);
        assert_eq!(plain[0], "0.txt");
        assert_eq!(plain[7], "7.txt");
        entries.push(build("少数.txt".into()));
        assert_eq!(sample(&entries).unwrap(), ["少数.txt"]);
        entries.extend((0..10).map(|i| build(format!("介绍{i}.txt"))));
        let selected = sample(&entries).unwrap();
        assert_eq!(selected.len(), 8);
        assert_eq!(selected[0], "少数.txt");
        assert_eq!(selected[7], "介绍6.txt");
        cancelled.store(true, Ordering::Release);
        assert!(sample(&entries).is_err());
    }

    #[test]
    fn preview_names_hide_direction_controls_and_do_not_spawn_new_lines() {
        assert_eq!(preview_name("a\u{202e}x\u{2028}\n\u{200b}b"), "a�x���b");
        assert_eq!(preview_name("设计/👩‍💻.txt"), "设计/👩‍💻.txt");
    }
}
