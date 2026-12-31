//! Archive maintenance visits this folder first, then all other images
//! in original listing order. The anchor is the browser's folder, never
//! the image last visited; otherwise a cross-folder sequence can loop.
use super::*;
use qing_model::Entry;
mod order;
pub(in crate::app::forms) use order::Sequence;

pub(in crate::app::forms::maintenance) struct Member {
    pub name: String,
    pub encrypted: bool,
    pub size: Option<u64>,
}

impl Member {
    fn from(name: &str, entry: &Entry) -> Self {
        Self {
            name: name.to_owned(),
            encrypted: entry.encrypted,
            size: entry.size_known.then_some(entry.size),
        }
    }
    pub(super) fn details(&self) -> String {
        metadata(&self.name, self.size, self.encrypted)
    }
}

fn metadata(name: &str, size: Option<u64>, encrypted: bool) -> String {
    let size = size.map_or_else(|| "大小未知".to_owned(), bytes);
    let state = if encrypted { "    已加密" } else { "" };
    if let Some((folder, _)) = name.rsplit_once('/') {
        format!("{size}{state}    ·    {}", caption(folder))
    } else {
        format!("{size}{state}")
    }
}

enum Choices {
    Selected(Member),
    List(Sequence),
}

fn choices(b: &Browser) -> Choices {
    for index in b.selected_indices() {
        if let Some(row) = b.row(index)
            && !row.is_dir
            && is_image(row.name)
            && let Some(entry) = row.entry
        {
            return Choices::Selected(Member::from(row.name, entry));
        }
    }
    Choices::List(Sequence::new(b))
}

impl Work {
    pub(crate) fn preview_images(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let r = self.reviewed("preview")?;
        self.allow_preview(&r.path)?;
        let b = self.tab().ok_or("压缩包已关闭。")?.browser().clone();
        b.check_paths()?;
        let mut f = self.form(FormType::Maintenance("image-list"), "图片预览", "预览");
        f.cancel = "返回压缩包".into();
        f.ticket = Some(Box::new(r.into()));
        self.show(f, w, cx);
        self.dialog_task(
            w,
            cx,
            move || Ok(choices(&b)),
            |v, choice, w, cx| match choice {
                Choices::Selected(entry) => {
                    if let Err(error) = v.replace_preview(entry, None, w, cx) {
                        v.error(error, cx);
                    }
                }
                Choices::List(rows) => {
                    let f = v.form.as_mut().unwrap();
                    if rows.len() == 0 {
                        f.submit.clear();
                        f.cancel = "关闭".into();
                        f.text("压缩包中没有支持预览的图片。");
                    } else {
                        f.note(format!("{} 张图片    ·    当前目录优先", rows.len()));
                        f.images = Some(rows);
                        f.add(Part::Table(RowText::Literal));
                        f.selected = Some(0);
                    }
                }
            },
        );
        Ok(())
    }

    pub(in crate::app::forms::maintenance) fn preview_listed_image(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (f, _) = self.preview_owner()?;
        let rows = f.image_rows().ok_or("预览列表已失效。")?;
        let (cursor, entry) = rows.open(f.selected.ok_or("请先选择一项。")?)?;
        self.start_preview(entry, false, PreviewInput::Initial, Some(cursor), w, cx)
    }

    fn advance_preview(
        &mut self,
        (cursor, entry): (Sequence, Member),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.preview_owner()?;
        // Esc returns to the last viewed item, even across folders.
        if let Some(parent) = self.form.as_mut().and_then(|f| f.parent.as_deref_mut())
            && let Some(i) = parent.image_rows().and_then(|list| cursor.highlight(list))
        {
            parent.selected = Some(i);
            navigation::reveal_index(&parent.sources_scroll, i);
        }
        self.replace_preview(entry, Some(cursor), w, cx)
    }

    pub(super) fn adjacent_image(
        &mut self,
        name: String,
        previous: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (f, tab) = self.preview_owner()?;
        if let Some(cursor) = &f.images {
            let frame = cursor.step(&name, previous)?;
            return self.advance_preview(frame, w, cx);
        }
        let browser = tab.browser().clone();
        self.dialog_task(
            w,
            cx,
            move || Sequence::new(&browser).step(&name, previous),
            |v, frame, w, cx| {
                if let Err(error) = v.advance_preview(frame, w, cx) {
                    v.error(error, cx);
                }
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Browser, Choices, Entry, Sequence, choices};
    use std::sync::Arc;

    fn archive(names: &[&str]) -> Browser {
        let entries = names
            .iter()
            .map(|name| Entry {
                name: name.to_string(),
                is_dir: name.ends_with('/'),
                encrypted: name.contains("secret"),
                size: 10,
                size_known: true,
                packed_size: 8,
                crc: String::new(),
                method: String::new(),
                modified: String::new(),
                created: String::new(),
                accessed: String::new(),
                comment: String::new(),
                attributes: String::new(),
            })
            .collect();
        Browser::new(Arc::new(entries))
    }

    #[test]
    fn sequence_keeps_original_folder_first_when_crossing_directories() {
        let mut b = archive(&[
            "root.jpg",
            "other/name.png",
            "./here/name.png",
            "here/readme",
            r"here\secret.webp",
            "here/empty.jpg/",
            "root2.tiff",
        ]);
        assert!(b.enter("here/"));
        let order = [
            "here/name.png",
            "here/secret.webp",
            "root.jpg",
            "other/name.png",
            "root2.tiff",
        ];
        let list = Sequence::new(&b);
        let other = Sequence::new(&b);
        assert!(list.is_chooser());
        assert_eq!(list.len(), order.len());
        assert!(list.row(order.len()).is_none() && list.open(order.len()).is_err());
        for (i, current) in order.iter().enumerate() {
            let (cursor, shown) = list.open(i).unwrap();
            assert_eq!(list.row(i), Some((*current, shown.details())));
            assert!(!cursor.is_chooser());
            assert_eq!(cursor.highlight(&list), Some(i));
            assert_eq!(cursor.highlight(&other), None);
            let (after, next) = cursor.step(current, false).unwrap();
            assert_eq!(after.highlight(&list), Some((i + 1) % order.len()));
            assert_eq!(next.name, order[(i + 1) % order.len()]);
            assert_eq!(next.encrypted, next.name.contains("secret"));
            assert!(after.step(current, true).is_err());
            let (back, prior) = after.step(&next.name, true).unwrap();
            assert_eq!(back.highlight(&list), Some(i));
            assert_eq!(prior.name, *current);
            let (_, direct) = list.step(current, false).unwrap();
            assert_eq!(direct.name, next.name);
        }
        assert!(list.step("not-here.png", false).is_err());
    }

    #[test]
    fn long_sequence_is_independent_of_visible_order_and_browser_lifetime() {
        let names: Vec<_> = (0..4096)
            .rev()
            .map(|i| format!("子目录/{i:04}.png"))
            .collect();
        let list = {
            let b = archive(&names.iter().map(String::as_str).collect::<Vec<_>>());
            Sequence::new(&b)
        };
        assert_eq!(list.len(), names.len());
        let (mut cursor, mut entry) = list.open(names.len() - 1).unwrap();
        for (i, name) in names.iter().enumerate() {
            (cursor, entry) = cursor.step(&entry.name, false).unwrap();
            assert_eq!(cursor.highlight(&list), Some(i));
            assert_eq!(&entry.name, name);
        }
    }

    #[test]
    fn selected_images_override_chooser_but_other_files_do_not() {
        let mut b = archive(&["document.txt", "one.PNG", "two.png"]);
        b.select(0, false, false);
        let Choices::List(rows) = choices(&b) else {
            panic!("missing chooser")
        };
        assert_eq!(rows.len(), 2);
        b.select(2, true, false);
        let Choices::Selected(image) = choices(&b) else {
            panic!("missing selected image")
        };
        assert_eq!(image.name, "two.png");
        let one = Sequence::new(&archive(&["only.bmp"]));
        assert!(one.step("only.bmp", false).is_err());
        assert!(one.step("only.bmp", true).is_err());
        assert!(
            Sequence::new(&archive(&["a.txt"]))
                .step("a.txt", false)
                .is_err()
        );
    }
}
