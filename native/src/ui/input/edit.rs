//! Identical editing rules for keys and the field menu. A revealed password
//! remains private. A cut removes text only after the copy has succeeded.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Edit {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Delete,
    All,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Available {
    pub private: bool,
    content: bool,
    selection: bool,
    undo: bool,
    redo: bool,
}

impl Available {
    pub(super) fn allows(self, edit: Edit) -> bool {
        match edit {
            Edit::Undo => !self.private && self.undo,
            Edit::Redo => !self.private && self.redo,
            Edit::Cut | Edit::Copy => !self.private && self.selection,
            Edit::Paste => true, // Defer clipboard reads until an explicit paste.
            Edit::Delete => self.selection,
            Edit::All => self.content,
        }
    }
}

impl Edit {
    pub(super) fn shortcut(key: &str, m: Modifiers) -> Option<Self> {
        if m.alt || m.platform {
            return None;
        }
        match key {
            "a" if m.control => Some(Self::All),
            "v" if m.control => Some(Self::Paste),
            "x" if m.control => Some(Self::Cut),
            "c" if m.control => Some(Self::Copy),
            "z" if m.control && m.shift => Some(Self::Redo),
            "z" if m.control => Some(Self::Undo),
            "y" if m.control => Some(Self::Redo),
            "insert" if m.control && !m.shift => Some(Self::Copy),
            "insert" if m.shift && !m.control => Some(Self::Paste),
            "delete" if m.shift && !m.control => Some(Self::Cut),
            _ => None,
        }
    }
}

impl Field {
    pub(super) fn available(&self) -> Available {
        Available {
            private: self.private,
            content: !self.buffer.text.is_empty(),
            selection: self.buffer.anchor != self.buffer.head,
            undo: !self.undo.is_empty(),
            redo: !self.redo.is_empty(),
        }
    }

    pub(super) fn edit(&mut self, command: Edit, w: &mut Window, cx: &mut Context<Self>) {
        if self.composing() || !self.available().allows(command) {
            return;
        }
        if let Some(memo) = &mut self.memo {
            memo.follow(false);
        }
        let b = &mut self.buffer;
        match command {
            Edit::All => {
                b.anchor = 0;
                b.head = b.text.len();
            }
            Edit::Paste => {
                let Some(s) = clipboard::read_text(cx).filter(|value| !value.is_empty()) else {
                    self.reject("没有可粘贴的文本", cx);
                    return;
                };
                if let Some(value) = self.accept(&s, true, None, cx) {
                    self.insert(value, cx);
                }
            }
            Edit::Copy | Edit::Cut => {
                let Some(hwnd) = window::handle(w) else {
                    self.reject("无法访问剪贴板，文本已保留", cx);
                    return;
                };
                let result = clipboard::reserve(hwnd, cx)
                    .and_then(|offer| offer.prepare_text(b.text[b.range()].to_owned()))
                    .and_then(|text| text.publish(hwnd, cx));
                if result.is_err() {
                    self.reject("复制失败，文本已保留", cx);
                } else if command == Edit::Cut {
                    self.insert("", cx);
                }
            }
            Edit::Delete => self.insert("", cx),
            Edit::Undo | Edit::Redo => {
                let (from, to) = if command == Edit::Redo {
                    (&mut self.redo, &mut self.undo)
                } else {
                    (&mut self.undo, &mut self.redo)
                };
                if let Some(v) = from.pop() {
                    to.push(std::mem::replace(b, v));
                    self.changed(cx);
                }
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Available, Edit, Modifiers};

    #[test]
    fn revealing_a_private_field_never_enables_copy_cut_or_undo() {
        let private = Available {
            private: true,
            content: true,
            selection: true,
            undo: true,
            redo: true,
        };
        for cmd in [Edit::Undo, Edit::Redo, Edit::Copy, Edit::Cut] {
            assert!(!private.allows(cmd));
            assert!(
                Available {
                    private: false,
                    ..private
                }
                .allows(cmd)
            );
        }
        for cmd in [Edit::All, Edit::Delete, Edit::Paste] {
            assert!(private.allows(cmd));
        }
        let empty = Available::default();
        assert!(!empty.allows(Edit::Delete));
        assert!(!empty.allows(Edit::Cut));
        assert!(!empty.allows(Edit::All));
        assert!(empty.allows(Edit::Paste));
    }

    #[test]
    fn editing_shortcuts_leave_composition_and_word_deletion_alone() {
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        assert_eq!(Edit::shortcut("c", ctrl), Some(Edit::Copy));
        assert_eq!(Edit::shortcut("insert", ctrl), Some(Edit::Copy));
        assert_eq!(Edit::shortcut("insert", shift), Some(Edit::Paste));
        assert_eq!(Edit::shortcut("delete", shift), Some(Edit::Cut));
        assert_eq!(Edit::shortcut("delete", ctrl), None);
        assert_eq!(
            Edit::shortcut(
                "z",
                Modifiers {
                    shift: true,
                    ..ctrl
                }
            ),
            Some(Edit::Redo)
        );
        assert_eq!(Edit::shortcut("v", Modifiers { alt: true, ..ctrl }), None);
    }
}
