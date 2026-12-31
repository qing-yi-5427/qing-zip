//! Each open archive owns its listing identity, view and decoding options.
//! Changing one tab must not alter another tab, even with equal leaf names.
use super::*;

pub(in crate::app) struct Tab {
    pub id: u64,
    pub name: String,
    pub title: titles::Title,
    pub path: String,
    pub password: Option<String>,
    pub codepage: Option<u32>,
    pub data: Box<Loaded>,
    pub last_destination: jobs::Destination,
    pub nested: Option<(u64, String)>,
    pub stale: bool,
    /// Independent of local search, sort, and folder projection generations.
    pub listing_epoch: u64,
    pub icons: bool,
    pub icon_size: u16,
    pub scroll: UniformListScrollHandle,
    pub tree_scroll: UniformListScrollHandle,
    pub horizontal: directory::ColumnView,
    pub viewport: directory::Viewport,
    pub pending: bool,
    pub(super) generation: Arc<AtomicU64>,
    interaction: u64,
}
impl Tab {
    pub fn browser(&self) -> &Browser {
        &self.data.browser
    }
    pub fn browser_mut(&mut self) -> &mut Browser {
        self.interaction = self.interaction.wrapping_add(1);
        &mut self.data.browser
    }
    pub fn target(&self) -> Target {
        Target {
            tab: self.id,
            listing: self.listing_epoch,
            projection: self.generation.load(Ordering::Acquire),
            interaction: self.interaction,
            pending: self.pending,
        }
    }

    pub fn archive_location(&self) -> Result<desktop::nested::ArchiveLocation, String> {
        if let Some((id, _)) = &self.nested {
            return desktop::nested::archive_location(*id, &self.path);
        }
        Ok(desktop::nested::ArchiveLocation {
            outer: self.path.clone(),
            display: self.path.clone(),
        })
    }

    pub fn review(&self) -> Result<EngineOptions, String> {
        if self.pending || self.stale {
            return Err("目录正在更新或已失效，请先刷新。".into());
        }
        let Some(revision) = self
            .data
            .listing
            .archive_revision
            .as_ref()
            .filter(|s| !s.is_empty())
        else {
            return Err("此归档可浏览，但无法确认原包版本。请刷新后重试。".into());
        };
        Ok(EngineOptions {
            password: self.password.clone(),
            codepage: self.codepage,
            reviewed_archive: Some(revision.clone()),
            ..Default::default()
        })
    }
    pub(in crate::app) fn numbered(&self) -> bool {
        !self.data.listing.details.conflicts.is_empty()
    }

    pub(in crate::app) fn check_manual_recycle(&self) -> Result<(), &'static str> {
        manual_recycle(
            self.nested.is_some(),
            self.data.listing.multi_volume,
            self.numbered(),
        )
    }

    pub fn editable(&self) -> bool {
        self.check_editable().is_ok()
    }

    pub(in crate::app) fn check_editable(&self) -> Result<(), &'static str> {
        let l = &self.data.listing;
        if self.pending || self.stale {
            Err("目录正在更新或已失效，请先刷新。")
        } else if l.multi_volume {
            Err("分卷压缩包不能直接修改。请先完整解压，再重新打包。")
        } else if self.numbered() {
            Err("归档含重名条目，不能直接修改。请先编号解压并核对文件。")
        } else if !l.details.editable {
            Err("当前压缩包只支持读取。请先解压所需文件，再重新打包。")
        } else if l.archive_revision.as_ref().is_none_or(String::is_empty) {
            Err("此归档可浏览，但无法确认原包版本。请刷新后重试。")
        } else {
            Ok(())
        }
    }
    pub fn one(&self) -> Result<qing_model::Row<'_>, String> {
        let b = self.browser();
        b.check_paths()?;
        if b.selection_len() != 1 {
            return Err("请选择一项。".into());
        }
        b.selected_indices()
            .next()
            .and_then(|i| b.row(i))
            .ok_or("未找到选择的项目。".into())
    }
    pub fn columns(&self, width: f32) -> usize {
        if self.icons {
            ((width - 24.) / (self.icon_size as f32)).floor().max(1.) as usize
        } else {
            1
        }
    }
    pub fn mark_stale(&mut self) {
        self.listing_epoch = self.listing_epoch.wrapping_add(1);
        self.stale = true;
        self.invalidate();
    }
    pub fn invalidate(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.pending = false;
        self.viewport.request = Projection::default();
    }
}

impl Tab {
    pub(super) fn new(
        id: u64,
        path: String,
        info: jobs::Opening,
        data: Box<Loaded>,
        prefs: &Preferences,
    ) -> Self {
        let name = info
            .nested
            .as_ref()
            .map_or_else(|| leaf(&path).to_owned(), |(_, n)| leaf(n).to_owned());
        let title = titles::Title::new(&name, &path, info.nested.as_ref());
        Self {
            id,
            title,
            name,
            path,
            last_destination: Default::default(),
            password: info.password,
            codepage: info.codepage,
            nested: info.nested,
            data,
            stale: false,
            listing_epoch: 0,
            icons: prefs.list_style == "icons",
            icon_size: prefs.icon_size,
            scroll: Default::default(),
            tree_scroll: Default::default(),
            horizontal: Default::default(),
            viewport: Default::default(),
            pending: false,
            generation: Default::default(),
            interaction: 0,
        }
    }

    pub(in crate::app) fn matches_listing(&self, id: u64, epoch: u64, path: &str) -> bool {
        self.id == id && self.listing_epoch == epoch && self.path == path
    }

    pub(super) fn replace_listing(
        &mut self,
        info: jobs::Opening,
        data: Box<Loaded>,
    ) -> Box<Loaded> {
        let old = self.viewport.request.previous(self.browser()).clone();
        self.invalidate();
        let retired = std::mem::replace(&mut self.data, data);
        self.stale = false;
        self.password = info.password;
        self.codepage = info.codepage;
        self.viewport.request = Projection::restore(old);
        retired
    }

    pub(super) fn retire(mut self) -> Box<Loaded> {
        self.invalidate();
        self.data
    }
}
#[cfg(test)]
mod tests;
