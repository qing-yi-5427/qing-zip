//! Keep canonical archive offsets, not one more name and formatted string
//! per image. No decoded pixels, file handles or credentials live here.
use super::{Browser, Entry, Member, is_image, metadata};
use qing_model::ArchiveMembers;
use std::sync::Arc;

struct Order {
    members: ArchiveMembers,
    offsets: Vec<usize>,
}

#[derive(Clone)]
pub(in crate::app::forms) struct Sequence {
    order: Arc<Order>,
    // None is the chooser. Its highlighted row lives with the form.
    current: Option<usize>,
}

impl Sequence {
    pub(super) fn new(b: &Browser) -> Self {
        let folder = b.folder().trim_end_matches('/');
        let mut offsets = vec![];
        let mut later = vec![];
        for (i, (name, entry)) in b.archive_members().enumerate() {
            if entry.is_dir || !is_image(name) {
                continue;
            }
            if name.rsplit_once('/').map_or("", |(path, _)| path) == folder {
                offsets.push(i);
            } else {
                later.push(i);
            }
        }
        if offsets.is_empty() {
            offsets = later;
        } else {
            offsets.extend(later);
        }
        Self {
            order: Arc::new(Order {
                members: b.member_index(),
                offsets,
            }),
            current: None,
        }
    }

    pub(in crate::app::forms) fn is_chooser(&self) -> bool {
        self.current.is_none()
    }

    pub(in crate::app::forms) fn len(&self) -> usize {
        self.order.offsets.len()
    }

    fn at(&self, i: usize) -> Option<(&str, &Entry)> {
        self.order.members.get(*self.order.offsets.get(i)?)
    }

    pub(in crate::app::forms) fn row(&self, i: usize) -> Option<(&str, String)> {
        self.at(i).map(|(name, entry)| {
            let size = entry.size_known.then_some(entry.size);
            (name, metadata(name, size, entry.encrypted))
        })
    }

    pub(super) fn open(&self, i: usize) -> Result<(Self, Member), String> {
        let (name, entry) = self.at(i).ok_or("当前图片已失效。")?;
        Ok((
            Self {
                order: self.order.clone(),
                current: Some(i),
            },
            Member::from(name, entry),
        ))
    }

    pub(super) fn highlight(&self, list: &Self) -> Option<usize> {
        self.current
            .filter(|_| list.is_chooser() && Arc::ptr_eq(&self.order, &list.order))
    }

    pub(super) fn step(&self, name: &str, previous: bool) -> Result<(Self, Member), String> {
        let count = self.len();
        if count == 0 {
            return Err("压缩包中没有支持预览的图片。".into());
        }
        // Only direct Space/Enter or selected-image previews need the
        // initial name lookup. The caller performs it off the UI thread.
        let i = match self.current {
            Some(i) if self.at(i).is_some_and(|(key, _)| key == name) => i,
            Some(_) => return Err("当前图片已失效。".into()),
            None => (0..count)
                .find(|i| self.at(*i).is_some_and(|(key, _)| key == name))
                .ok_or("当前图片已失效。")?,
        };
        if count == 1 {
            return Err("此压缩包只有一张图片。".into());
        }
        let target = if previous {
            (i + count - 1) % count
        } else {
            (i + 1) % count
        };
        self.open(target)
    }
}
