use super::*;

/// The private archive path is used only for engine requests. Captions of
/// nested locations use a logical ancestry supplied by the originating tab.
#[derive(Clone)]
pub struct ArchiveLocation {
    /// Keep a nested working copy alive while the window (including its
    /// "return to initial archive" command) or an asynchronous read holds it.
    pub lease: Option<qing_desktop::nested::SessionLease>,
    pub browser: Browser,
    pub path: String,
    pub display_path: String,
    pub password: Option<String>,
    pub codepage: Option<u32>,
    pub revision: Option<String>,
    pub editable: bool,
}

impl ArchiveLocation {
    pub(super) fn label(&self) -> &str {
        if self.display_path.is_empty() {
            leaf(&self.path)
        } else {
            &self.display_path
        }
    }

    pub(super) fn prepare(&mut self) {
        self.browser.search("", Scope::Folder);
        self.browser.set_flat(false);
        self.browser.clear_selection();
    }
}

#[derive(Clone)]
pub(super) enum Place {
    Local(LocalBrowser),
    Archive(ArchiveLocation),
}

pub(super) struct Item<'a> {
    pub name: &'a str,
    pub path: &'a str,
    pub directory: bool,
    pub linked: bool,
    pub size: Option<u64>,
    pub encrypted: bool,
}

// Browser and LocalBrowser share the Listing implementation. A single match
// keeps both panes' keyboard and pointer selection semantics identical.
macro_rules! both {
    ($place:expr, $b:ident => $body:expr) => {
        match $place {
            Place::Local($b) => $body,
            Place::Archive(ArchiveLocation { browser: $b, .. }) => $body,
        }
    };
}
pub(super) use both;

impl Place {
    pub fn archive(&self) -> Option<&ArchiveLocation> {
        if let Self::Archive(a) = self {
            Some(a)
        } else {
            None
        }
    }

    pub fn local(&self) -> Option<&LocalBrowser> {
        if let Self::Local(b) = self {
            Some(b)
        } else {
            None
        }
    }

    pub fn path(&self) -> &str {
        match self {
            Self::Local(b) => b.path(),
            Self::Archive(a) => a.browser.folder(),
        }
    }

    pub fn address(&self) -> String {
        match self {
            Self::Local(b) if b.path().is_empty() => "此电脑".into(),
            Self::Local(b) => b.path().to_owned(),
            Self::Archive(a) => {
                let folder = a.browser.folder();
                if folder.is_empty() {
                    caption(a.label())
                } else {
                    format!(
                        "{}  /  {}",
                        caption(a.label()),
                        caption(folder.trim_end_matches('/'))
                    )
                }
            }
        }
    }

    /// Keep the location that defines a transfer visible in narrow panes.
    /// Full logical paths are still available on hover and in confirmations.
    pub fn breadcrumb(&self) -> String {
        let (start, path) = match self {
            Self::Archive(a) => (leaf(a.label()), a.browser.folder().trim_end_matches('/')),
            Self::Local(b) if b.path().is_empty() => return "此电脑".into(),
            Self::Local(b) => {
                let path = b.path().trim_end_matches(['\\', '/']);
                path.split_once(['\\', '/']).unwrap_or((path, ""))
            }
        };
        if path.is_empty() {
            return caption(start);
        }
        let mut parts = path.rsplit(['\\', '/']);
        let tail = parts.next().unwrap_or_default();
        let previous = parts.next();
        let more = parts.next().is_some();
        let value = match (more, previous) {
            (true, Some(pre)) => format!("{start}  ›  …  ›  {pre}  ›  {tail}"),
            (false, Some(pre)) => format!("{start}  ›  {pre}  ›  {tail}"),
            _ => format!("{start}  ›  {tail}"),
        };
        caption(&value)
    }

    pub fn count(&self) -> usize {
        both!(self,b=>b.len())
    }
    pub fn selected(&self, i: usize) -> bool {
        both!(self,b=>b.selected(i))
    }
    pub fn selected_count(&self) -> usize {
        both!(self,b=>b.selection_len())
    }
    pub fn single_selection_name(&self) -> Option<&str> {
        if self.selected_count() != 1 {
            return None;
        }
        let i = both!(self,b=>b.selected_indices().next())?;
        self.item(i).map(|item| item.name)
    }
    pub fn cursor(&self) -> Option<usize> {
        both!(self,b=>b.cursor())
    }
    pub fn query(&self) -> &str {
        both!(self,b=>b.query())
    }
    pub fn column(&self) -> Column {
        both!(self,b=>b.column())
    }
    pub fn descending(&self) -> bool {
        both!(self,b=>b.descending())
    }
    pub fn tree_len(&self) -> usize {
        both!(self,b=>b.tree_len())
    }
    pub fn tree_row(&self, i: usize) -> Option<TreeRow<'_>> {
        both!(self,b=>b.tree_row(i))
    }
    pub fn can_back(&self) -> bool {
        both!(self,b=>b.can_back())
    }
    pub fn can_forward(&self) -> bool {
        both!(self,b=>b.can_forward())
    }

    pub fn item(&self, i: usize) -> Option<Item<'_>> {
        match self {
            Self::Local(b) => b.row(i).map(|row| Item {
                name: &row.name,
                path: &row.path,
                directory: row.is_dir,
                linked: row.linked,
                size: Some(row.size),
                encrypted: false,
            }),
            Self::Archive(a) => a.browser.row(i).map(|row| Item {
                name: row.leaf,
                path: row.name,
                directory: row.is_dir,
                linked: false,
                size: row.size,
                encrypted: row.encrypted,
            }),
        }
    }

    /// Search includes descendants. Show the relative parent for a match
    /// outside the currently displayed folder (and before any transfer).
    pub fn match_parent<'a>(&self, item: &Item<'a>) -> Option<&'a str> {
        let archive = self.archive()?;
        if archive.browser.query().is_empty() {
            return None;
        }
        let relative = item.path.strip_prefix(archive.browser.folder())?;
        relative
            .trim_end_matches('/')
            .rsplit_once('/')
            .map(|(parent, _)| parent)
    }

    pub fn single_local(&self) -> Option<&qing_model::LocalEntry> {
        let b = self.local()?;
        if b.selection_len() != 1 || b.path().is_empty() || b.failed() {
            return None;
        }
        b.row(b.selected_indices().next()?).filter(|e| !e.linked)
    }

    pub fn endpoint(&self) -> workspace::Endpoint<'_> {
        match self {
            Self::Local(b) => workspace::Endpoint::Local(b),
            Self::Archive(a) => workspace::Endpoint::Archive {
                browser: &a.browser,
                path: &a.path,
                password: a.password.as_deref(),
                codepage: a.codepage,
                revision: a.revision.as_deref(),
                editable: a.editable,
            },
        }
    }
}

pub(super) struct Pane {
    pub location: Option<Place>,
    pub last_local: Option<LocalBrowser>,
    pub path: Entity<Field>,
    pub search: Entity<Field>,
    pub search_visible: bool,
    pub tree_visible: bool,
    pub tree_cursor: Option<usize>,
    pub list_drag: std::rc::Rc<std::cell::Cell<Option<f32>>>,
    pub tree_drag: std::rc::Rc<std::cell::Cell<Option<f32>>>,
    pub list: UniformListScrollHandle,
    pub tree: UniformListScrollHandle,
    pub origin_scroll: Option<UniformListScrollHandle>,
    pub epoch: Arc<AtomicU64>,
    pub pending: bool,
    pub listing: Option<Control>,
    pub auto_refresh: bool,
    pub probe_failed: bool,
    pub probing: bool,
    pub stale: bool,
    pub error: Option<String>,
}

impl Pane {
    pub fn new(t: Palette, cx: &mut App) -> Self {
        let path = Field::new(cx, "", "输入文件夹路径", false, t);
        path.update(cx, |field, _| field.inline());
        let search = Field::new(cx, "", "搜索此位置", false, t);
        search.update(cx, |field, _| field.inline());
        Self {
            location: None,
            last_local: None,
            path,
            search,
            search_visible: false,
            tree_visible: false,
            tree_cursor: None,
            list_drag: Default::default(),
            tree_drag: Default::default(),
            list: Default::default(),
            tree: Default::default(),
            origin_scroll: None,
            epoch: Default::default(),
            pending: false,
            listing: None,
            auto_refresh: true,
            probe_failed: false,
            probing: false,
            stale: false,
            error: None,
        }
    }

    pub fn next(&mut self) -> u64 {
        if let Some(listing) = self.listing.take() {
            let _ = listing.cancel();
        }
        self.epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn sync_inputs(&mut self, cx: &mut App) {
        let path = self.location.as_ref().map_or("", Place::path);
        let query = self.location.as_ref().map_or("", Place::query);
        if self.path.read(cx).value() != path {
            self.path.update(cx, |f, c| f.set(path, c));
        }
        if self.search.read(cx).value() != query {
            self.search.update(cx, |f, c| f.set(query, c));
        }
        self.search_visible |= !query.is_empty();
    }

    pub fn can_search(&self) -> bool {
        self.location.is_some() && self.listing.is_none()
    }

    pub fn matches(&self, token: u64) -> bool {
        self.epoch.load(Ordering::Acquire) == token
    }

    pub fn selected_count(&self) -> usize {
        self.location.as_ref().map_or(0, Place::selected_count)
    }

    pub fn ready(&self) -> Result<&Place, String> {
        if self.pending {
            return Err("请等待位置读取完成。".into());
        }
        if self.stale {
            return Err("压缩包已改变，请先刷新。".into());
        }
        let location = self.location.as_ref().ok_or("请选择位置。")?;
        if location.local().is_some_and(LocalBrowser::failed) {
            return Err("文件夹不可用，请刷新后重试。".into());
        }
        Ok(location)
    }
}
