//! The engine may coalesce several volume paths into one output. Present
//! actual directories, pending nodes and retained files separately.
use super::DeepReceipt;

pub(in crate::batch) struct Line<'a> {
    pub path: &'a str,
    pub description: &'a str,
    pub tag: &'static str,
    pub folder: bool,
    pub pending: bool,
}

impl DeepReceipt {
    fn waiting_to_save(&self) -> Option<&str> {
        if self.closed || self.publish_error.is_none() {
            return None;
        }
        self.recovery.as_deref()
    }

    fn paths(&self) -> [(&[String], &'static str, bool); 7] {
        [
            (&self.outputs, "输出目录", true),
            (&self.retained, "保留压缩包", false),
            (&self.matching, "同名文件", false),
            (&self.protected, "保持完整", false),
            (&self.recycled, "已回收原包", false),
            (&self.retained_sources, "已保留原包", false),
            (&self.uncertain_sources, "结果未确认", false),
        ]
    }

    pub(in crate::batch) fn visible_count(&self) -> usize {
        let paths: usize = self.paths().iter().map(|(items, _, _)| items.len()).sum();
        (self.pending.len() + usize::from(self.waiting_to_save().is_some()) + paths).max(1)
    }

    pub(in crate::batch) fn line(&self, mut index: usize) -> Option<Line<'_>> {
        if let Some(p) = self.pending.get(index) {
            return Some(Line {
                path: &p.source,
                description: &p.reason,
                tag: if self.closed {
                    "已结束"
                } else {
                    "待处理"
                },
                folder: false,
                pending: !self.closed,
            });
        }
        // Keep the pending indices stable for retry/skip. Put an outstanding
        // save ahead of completed outputs, even in a long batch.
        let first = index == 0;
        index = index.checked_sub(self.pending.len())?;
        if let Some(path) = self.waiting_to_save() {
            if index == 0 {
                return Some(Line {
                    path: "已校验的数据",
                    description: path,
                    tag: "等待保存",
                    // The recovery folder has its own action. It must never
                    // enable "查看输出" or a pending-member command.
                    folder: false,
                    pending: false,
                });
            }
            index -= 1;
        }
        for (items, tag, folder) in self.paths() {
            if let Some(path) = items.get(index) {
                return Some(Line {
                    path,
                    description: path,
                    tag,
                    folder,
                    pending: false,
                });
            }
            index = index.checked_sub(items.len())?;
        }
        first.then_some(Line {
            path: "深度解压",
            description: &self.summary,
            tag: "处理结果",
            folder: false,
            pending: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::DeepReceipt;
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn failed_publication_coexists_with_pending_and_completed_roots() {
        let data = json!({
            "deep_session": 19,
            "outputs": ["first", "second"],
            "pending": [{"node":7, "name":"pending.zip"}],
            "publish_error": "blocked",
            "recovery_path": "recover",
            "retained_originals": ["source.zip"]
        });
        let mut r = DeepReceipt::read(&data, Arc::from([0, 1, 2, 3]), false).unwrap();
        assert_eq!(r.visible_count(), 5);
        assert!(r.line(0).unwrap().pending);
        let save = r.line(1).unwrap();
        assert_eq!((save.tag, save.description), ("等待保存", "recover"));
        assert!(!save.folder && !save.pending);
        assert!(r.line(2).unwrap().folder);
        assert_eq!(r.line(3).unwrap().path, "second");
        assert_eq!(r.line(4).unwrap().tag, "已保留原包");
        assert!(r.line(r.visible_count()).is_none());

        r.closed = true;
        assert_eq!(r.visible_count(), 4);
        assert_eq!(r.line(0).unwrap().tag, "已结束");
        assert_eq!(r.line(1).unwrap().path, "first");
        assert!(r.line(r.visible_count()).is_none());
    }

    #[test]
    fn fallback_summary_only_appears_without_a_detail_or_save_row() {
        let data = json!({"deep_session": 9, "summary": "none", "recovery_path": "scratch"});
        let mut r = DeepReceipt::read(&data, Arc::from([0]), false).unwrap();
        assert_eq!(r.visible_count(), 1);
        assert_eq!(r.line(0).unwrap().description, "none");
        r.publish_error = Some("blocked".into());
        assert_eq!(r.visible_count(), 1);
        assert_eq!(r.line(0).unwrap().description, "scratch");
        assert!(r.line(1).is_none());
    }
}
