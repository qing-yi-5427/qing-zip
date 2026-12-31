//! Locate a successful ordinary creation on the navigation worker. Keep
//! paging bounded: every page read entails another directory enumeration.
use super::{LocalBrowser, LocalEntry, Scope};
use std::path::Path;

const CHANGED: &str = "无法确认新建项目，未自动选择。请刷新核对。";
const STOPPED: &str = "已停止定位。";

impl LocalBrowser {
    /// Discard only the row invalidated by the original output receipt.
    pub fn forget_unverified_output(&mut self, path: &str) {
        self.forget_selection(path);
    }

    /// Search all loaded pages regardless of the active filter. Only a matching
    /// worker receipt may replace the current filter, selection and focus.
    pub fn reveal_created_while(
        &mut self,
        item: &LocalEntry,
        current: impl Fn() -> bool,
    ) -> Result<(), &'static str> {
        self.reveal_with(item, current, Self::load_more)
    }

    pub(super) fn reveal_with(
        &mut self,
        item: &LocalEntry,
        current: impl Fn() -> bool,
        load: impl FnOnce(&mut Self) -> Result<bool, String>,
    ) -> Result<(), &'static str> {
        if !current() {
            return Err(STOPPED);
        }
        if self.failed()
            || self.path().is_empty()
            || item.linked
            || item.revision.is_empty()
            || Path::new(&item.path).parent() != Some(Path::new(self.path()))
        {
            return Err(CHANGED);
        }
        let matches_receipt = |view: &Self| {
            view.loaded_rows().find(|r| r.path == item.path).map(|r| {
                !r.linked
                    && r.name == item.name
                    && r.is_dir == item.is_dir
                    && r.size == item.size
                    && r.revision == item.revision
            })
        };
        let mut next = self.clone();
        let mut found = matches_receipt(self);
        if found.is_none() && next.has_more() {
            if !current() {
                return Err(STOPPED);
            }
            load(&mut next).map_err(|_| "无法读取下一页，请刷新核对新建项目。")?;
            found = matches_receipt(&next);
        }
        if !current() {
            return Err(STOPPED);
        }
        match found {
            Some(true) => {
                next.search("", Scope::Folder);
                let index = next.position(&item.path).ok_or(CHANGED)?;
                next.select(index, false, false);
                *self = next;
                Ok(())
            }
            None if next.has_more() => {
                // Keep the page already fetched and the user's current view.
                // Later manual pagination must not steal focus.
                *self = next;
                Err("新建项目可能在后续页，请继续加载。")
            }
            _ => Err(CHANGED),
        }
    }
}
