//! Drafts are scoped to this window. Only a fresh inspection provides the
//! receipt for an edit. Loading a draft transfers text, never its receipt.
use super::*;

pub(super) struct Draft {
    pub path: String,
    kind: LinkKind,
    receipt: file_workspace::LinkReceipt,
    target: String,
    review: bool,
}

pub(super) fn complete(receipt: &file_workspace::LinkReceipt) -> bool {
    !receipt.volume.is_empty()
        && !receipt.file_id.is_empty()
        && !receipt.tag.is_empty()
        && !receipt.reparse_sha256.is_empty()
}

pub(super) fn same_object(
    old: &file_workspace::LinkReceipt,
    current: &file_workspace::LinkReceipt,
) -> bool {
    complete(old)
        && complete(current)
        && old.volume == current.volume
        && old.file_id == current.file_id
        && old.tag == current.tag
}

impl Draft {
    fn same_object(&self, link: &workspace::ReviewedLink) -> bool {
        self.path == link.path
            && self.kind == link.kind
            && same_object(&self.receipt, &link.receipt)
    }
}

pub(super) struct Editor {
    pub link: workspace::ReviewedLink,
    pub clear: bool,
    pending: Option<Draft>,
}

impl Editor {
    fn open(
        link: workspace::ReviewedLink,
        draft: Option<Draft>,
    ) -> (Self, Option<String>, Option<&'static str>) {
        let mut target = link.can_edit.then(|| link.target.clone());
        let mut pending = None;
        let mut notice = None;
        if let Some(mut draft) = draft {
            if !draft.same_object(&link) {
                notice = Some("无法确认仍是同一个链接，未恢复旧草稿。");
            } else if !link.can_edit {
                notice = Some("链接现在只支持查看，未恢复旧草稿。");
            } else if draft.target != link.target {
                if draft.review || draft.receipt != link.receipt {
                    draft.review = true;
                    pending = Some(draft);
                } else {
                    target = Some(draft.target);
                }
            }
        }
        (
            Self {
                link,
                clear: false,
                pending,
            },
            target,
            notice,
        )
    }

    pub fn can_submit(&self, target: &str) -> bool {
        self.link.can_edit && (self.clear || target != self.link.target)
    }

    pub fn offer_note(&self, current: &str) -> Option<&'static str> {
        if !self.link.can_edit || self.clear || current != self.link.target {
            return None;
        }
        let prior = self.pending.as_ref()?;
        Some(if prior.receipt == self.link.receipt {
            "已重新读取当前目标，之前的草稿仍可使用。"
        } else {
            "链接数据已变化，请先核对当前目标。"
        })
    }

    pub fn load(&mut self, current: &str) -> Option<String> {
        self.offer_note(current)?;
        Some(self.pending.take()?.target)
    }

    fn save(&mut self, target: String) -> Option<Draft> {
        if !self.link.can_edit {
            return None;
        }
        if target == self.link.target {
            return self.pending.take();
        }
        Some(Draft {
            path: self.link.path.clone(),
            kind: self.link.kind,
            receipt: self.link.receipt.clone(),
            target,
            review: false,
        })
    }
}

impl Files {
    pub(super) fn keep_draft(&mut self, editor: &mut Editor, target: String) {
        self.drafts.retain(|d| d.path != editor.link.path);
        if let Some(draft) = editor.save(target) {
            if self.drafts.len() >= 16 {
                self.drafts.pop_front();
            }
            self.drafts.push_back(draft);
        }
    }

    pub(super) fn inspect(&mut self, path: String, w: &mut Window, cx: &mut Context<Self>) {
        match workspace::inspect_link(&path) {
            Ok(req) => self.start(req, Intent::Inspected { path }, "正在读取链接…", w, cx),
            Err(error) => self.error(error, cx),
        }
    }

    pub(super) fn reload_link(&mut self, path: String, w: &mut Window, cx: &mut Context<Self>) {
        self.dismiss(w, cx);
        // A deliberate refresh must show the actual target, even if its
        // receipt is unchanged. Do not lose typed text on failure or retry.
        if let Some(draft) = self.drafts.iter_mut().find(|d| d.path == path) {
            draft.review = true;
        }
        self.inspect(path, w, cx);
    }

    pub(super) fn edit_target(
        &mut self,
        link: workspace::ReviewedLink,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = self
            .drafts
            .iter()
            .position(|d| d.path == link.path)
            .and_then(|at| self.drafts.remove(at));
        let (editor, target, notice) = Editor::open(link, draft);
        let fields = target
            .into_iter()
            .map(|text| (text, "目标路径", false))
            .collect();
        self.show(Sheet::Edit(Box::new(editor)), fields, w, cx);
        if let Some(notice) = notice {
            self.error(notice, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Draft, Editor, LinkKind, Sheet, file_workspace, workspace};

    // Synthetic values only. No service, Windows path or file operation.
    fn metadata() -> workspace::ReviewedLink {
        workspace::ReviewedLink {
            path: "object".into(),
            kind: LinkKind::Wsl,
            target: "actual".into(),
            print_target: String::new(),
            relative: false,
            can_edit: true,
            edit_reason: None,
            receipt: file_workspace::LinkReceipt {
                volume: "v".into(),
                file_id: "one".into(),
                tag: "link".into(),
                reparse_sha256: "previous".into(),
            },
        }
    }

    fn draft() -> Draft {
        Editor::open(metadata(), None)
            .0
            .save("draft".into())
            .unwrap()
    }

    #[test]
    fn only_unchanged_receipts_resume_automatically_and_refresh_always_shows_the_target() {
        let (editor, field, _) = Editor::open(metadata(), Some(draft()));
        assert_eq!(field.as_deref(), Some("draft"));
        assert!(editor.can_submit("draft"));
        let mut saved = draft();
        saved.review = true;
        let (mut editor, field, _) = Editor::open(metadata(), Some(saved));
        assert_eq!(field.as_deref(), Some("actual"));
        assert!(!editor.can_submit("actual"));
        assert_eq!(editor.load("actual").as_deref(), Some("draft"));
        assert!(editor.load("actual").is_none());
    }

    #[test]
    fn changed_data_requires_explicit_load_and_the_edit_uses_only_the_new_receipt() {
        let mut changed = metadata();
        changed.receipt.reparse_sha256 = "fresh".into();
        let (mut editor, field, _) = Editor::open(changed.clone(), Some(draft()));
        assert_eq!(field.as_deref(), Some("actual"));
        assert!(editor.load("new typing").is_none());
        editor.clear = true;
        assert!(editor.load("actual").is_none());
        assert!(Sheet::Edit(Box::new(editor)).requires_confirmation());
        let (mut editor, _, _) = Editor::open(changed.clone(), Some(draft()));
        let saved = editor.save("actual".into()).unwrap();
        assert!(saved.review);
        let (mut editor, _, _) = Editor::open(changed, Some(saved));
        let text = editor.load("actual").unwrap();
        let request =
            workspace::edit_link(&editor.link, workspace::LinkChange::Update(&text)).unwrap();
        assert_eq!(request.link_target.as_deref(), Some("draft"));
        assert_eq!(request.link_receipt.unwrap().reparse_sha256, "fresh");
    }

    #[test]
    fn replacement_missing_identity_and_readonly_links_never_inherit_a_draft() {
        let mut replacement = metadata();
        replacement.receipt.file_id = "two".into();
        let mut unknown = metadata();
        unknown.receipt.tag.clear();
        let mut readonly = metadata();
        readonly.can_edit = false;
        for link in [replacement, unknown, readonly] {
            let expected = link.can_edit.then_some("actual");
            let (mut editor, field, message) = Editor::open(link, Some(draft()));
            assert_eq!(field.as_deref(), expected);
            assert!(message.is_some());
            assert!(editor.load("actual").is_none());
            assert!(editor.save("actual".into()).is_none());
        }
    }
}
