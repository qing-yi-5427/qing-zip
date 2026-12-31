use super::*;
use desktop::{deep_extract, edit_copies};
mod checklist;
mod copies;
mod folders;

// A nested recovery entry may only be exported through its pinned proof.
// Never give a reveal action to its private temporary path, even if the
// selection changes between rendering a button and invoking it.
fn external_path(records: &Value, selected: Option<usize>) -> Option<&str> {
    let item = records.get(selected?)?;
    if item["nested"] != false {
        return None;
    }
    item["path"].as_str().filter(|p| !p.is_empty())
}

impl Form {
    pub(in crate::app::forms) fn external_copy_path(&self) -> Option<&str> {
        if !matches!(self.kind, FormType::Tool("copies")) {
            return None;
        }
        external_path(&self.data, self.selected)
    }
}

impl Work {
    pub(super) fn recovery_list(&mut self, key: Key, w: &mut Window, cx: &mut Context<Self>) {
        let copies = key == "copies";
        let mut f = self.form(
            FormType::Tool(key),
            if copies {
                "保留的编辑副本"
            } else {
                "深度解压恢复目录"
            },
            "",
        );
        if copies {
            f.width = 666.;
        }
        self.show(f, w, cx);
        if copies {
            self.dialog_task(
                w,
                cx,
                || edit_copies::retained_edits().map(copies::List::new),
                |v, list, _, _| {
                    if let Some(f) = &mut v.form {
                        list.show(f);
                    }
                },
            );
        } else {
            self.refresh_recovery(w, cx);
        }
    }
    pub(super) fn open_recovery(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or("窗口已关闭。")?;
        if let Some(list) = &f.recovery {
            let path = list
                .rows()
                .get(f.index()?)
                .ok_or("目录已失效。")?
                .path
                .clone();
            self.reveal(path, w, cx);
            return Ok(());
        }
        let path = f
            .external_copy_path()
            .ok_or("请重新选择编辑副本。内层副本请直接另存到新位置。")?
            .to_owned();
        self.reveal(path, w, cx);
        Ok(())
    }
    pub(super) fn storage_submit(
        &mut self,
        key: Key,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let f = self.form.as_ref().ok_or("窗口已关闭。")?;
        if key == "copies" {
            let (id, name, version) = copies::chosen(&f.data, &f.rows, f.index()?)?;
            self.save_retained_copy(id, name, version, w, cx);
        } else if key == "recovery" {
            return self.review_recovery(w, cx);
        } else {
            return self.recycle_selected(w, cx);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::external_path;

    #[test]
    fn changing_the_retained_selection_never_reveals_nested_or_stale_paths() {
        let records = serde_json::json!([
            {"path": "edited/one.txt", "nested": false},
            {"path": "private/inner.zip", "nested": true},
            {"path": "edited/two.txt", "nested": false},
            {"path": "private/unknown.zip"},
            {"path": "", "nested": false},
        ]);
        for (index, expected) in [
            (0, Some("edited/one.txt")),
            (1, None),
            (2, Some("edited/two.txt")),
            (1, None),
            (0, Some("edited/one.txt")),
            (3, None),
            (4, None),
            (5, None),
        ] {
            assert_eq!(external_path(&records, Some(index)), expected);
        }
        assert_eq!(external_path(&records, None), None);
    }
}
