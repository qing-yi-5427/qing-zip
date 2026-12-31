//! Expose only public archive metadata to an active accessibility client.
//! The ordinal refers to the whole filtered view, including off-screen rows.
use accesskit::Node;
use qing_model::Row;

pub(super) struct Description {
    index: usize,
    text: String,
}

impl Description {
    pub fn new(row: Row<'_>, index: usize, total: usize) -> Self {
        let sizes = (!row.is_dir).then(|| (row.size, row.packed_size, row.shared_compression()));
        Self::describe(index, total, sizes, row.encrypted)
    }

    fn describe(
        index: usize,
        total: usize,
        sizes: Option<(Option<u64>, Option<u64>, bool)>,
        encrypted: bool,
    ) -> Self {
        use std::fmt::Write;
        let mut text = format!("第 {} 项，共 {total} 项", index + 1);
        if let Some((size, packed, shared)) = sizes {
            if let Some(bytes) = size {
                let _ = write!(text, "，大小 {bytes} 字节");
            } else {
                text.push_str("，大小未知");
            }
            if shared {
                text.push_str("，共享压缩");
            } else if let Some(bytes) = packed {
                let _ = write!(text, "，压缩后 {bytes} 字节");
            } else {
                text.push_str("，压缩后大小未提供");
            }
        } else {
            text.push_str("，文件夹");
        }
        if encrypted {
            text.push_str("，已加密");
        }
        Self { index, text }
    }

    pub fn apply(&self, node: &mut Node) {
        node.set_position_in_set(self.index);
        node.set_description(self.text.as_str());
    }
}

#[cfg(test)]
mod tests {
    use super::Description;
    use accesskit::{Node, Role};

    #[test]
    fn virtual_rows_do_not_confuse_zero_unknown_shared_and_folders() {
        let mut node = Node::new(Role::ListBoxOption);
        for (sizes, encrypted, expected) in [
            (None, false, "文件夹"),
            (
                Some((Some(0), Some(0), false)),
                false,
                "大小 0 字节，压缩后 0 字节",
            ),
            (
                Some((None, None, false)),
                false,
                "大小未知，压缩后大小未提供",
            ),
            (
                Some((Some(43), None, true)),
                true,
                "大小 43 字节，共享压缩，已加密",
            ),
        ] {
            Description::describe(99_999, 100_000, sizes, encrypted).apply(&mut node);
            assert_eq!(node.position_in_set(), Some(99_999));
            assert_eq!(
                node.description().unwrap(),
                format!("第 100000 项，共 100000 项，{expected}")
            );
        }
    }
}
