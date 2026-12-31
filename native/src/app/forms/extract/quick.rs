//! A one-click command always targets the original archive's parent. Folder
//! navigation, ambiguous scope or a missing password require a visible review.
use super::*;

impl Quick {
    pub(in crate::app) fn preferred(prefs: &Preferences) -> Self {
        if prefs.deep_extract {
            Self::Deep
        } else if prefs.same_folder {
            Self::Smart
        } else {
            Self::Direct
        }
    }

    pub(in crate::app) fn label(self, selection: bool) -> &'static str {
        match (self, selection) {
            (Self::Smart, false) => "智能解压",
            (Self::Deep, false) => "深度解压",
            (Self::Direct, false) => "解压到此处",
            (Self::Smart, true) => "智能解压选中项",
            (Self::Deep, true) => "深度解压选中项",
            (Self::Direct, true) => "选中项解压到此处",
        }
    }

    pub(in crate::app) fn hint(self, selection: bool) -> &'static str {
        match (self, selection) {
            (Self::Smart, false) => "在原包旁立即解压，按内容决定是否新建同名目录",
            (Self::Deep, false) => "在原包旁新建独立目录并展开内层压缩包，保留原包",
            (Self::Direct, false) => "立即将内容解压到原包所在目录",
            (Self::Smart, true) => "在原包旁立即解压选中项，按内容决定是否新建同名目录",
            (Self::Deep, true) => "在原包旁新建独立目录，只展开所选内容",
            (Self::Direct, true) => "立即将选中项解压到原包所在目录",
        }
    }
}

impl Tab {
    /// Called while painting. All checks must be independent of the number
    /// of selected rows. Exact encrypted membership is checked on submission.
    pub(in crate::app) fn can_quick_extract(&self) -> bool {
        let b = self.browser();
        !self.pending
            && !self.stale
            && self.nested.is_none()
            && self.data.listing.details.conflicts.is_empty()
            && self
                .data
                .listing
                .archive_revision
                .as_ref()
                .is_some_and(|s| !s.is_empty())
            && (b.selection_len() > 0 || (b.folder().is_empty() && self.query().is_empty()))
            && (self.password.is_some()
                || (self.data.listing.header_encrypted == Some(false)
                    && (!b.archive_has_encrypted_members() || b.selection_len() > 0)))
    }
}

impl Work {
    pub(super) fn deep_output(&self, req: &mut Request) {
        req.operation = "deep-extract".into();
        // Reviewed sheets can carry task-specific limits. One-click
        // requests start without a draft and inherit the current defaults.
        req.deep
            .get_or_insert_with(|| self.prefs.deep_limits.clone())
            .dedicated_output = true;
    }

    pub(super) fn quick_extraction(
        &mut self,
        mut req: Request,
        range: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = self.tab().ok_or("请先打开压缩包。")?;
        // An immediate command has no editable sheet to retain. The worker
        // registry also checks actual projected destinations atomically.
        let mut occupied = 0;
        for job in self.jobs.iter().filter(|job| job.running()) {
            match job.operation.as_str() {
                "extract" | "deep-extract" if job.path == tab.path => {
                    return Err("这个压缩包正在解压。".into());
                }
                "extract" | "deep-extract" => occupied += 1,
                "deep-resume" => return Err("正在继续上次的解压，请等待完成。".into()),
                _ => {}
            }
        }
        if occupied >= 2 {
            return Err("已有两个解压任务在运行，请稍后再试。".into());
        }
        req.options.selected = self.members(range)?;
        req.require_selection = range != "all";
        tab.scope_password(&mut req, range);
        req.options.overwrite = match self.prefs.overwrite.as_str() {
            "skip" => "skip",
            "rename" => "rename",
            _ => "error",
        }
        .into();
        self.start(
            Ticket {
                remember: req.options.password.is_some() && self.prefs.remember,
                request: req,
                ..Default::default()
            },
            Intent::Extract {
                open: self.prefs.open_after,
                close: self.prefs.close_after,
            },
            w,
            cx,
        );
        Ok(())
    }
}
