//! Preserve view context, never the old listing or a transferable selection.
use super::{Arc, Contents, LocalBrowser, LocalEntry};
use crate::{Column, Scope};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalDestination {
    Up,
    Back,
    Forward,
    History(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalArrival {
    Stayed,
    Loaded,
    FolderChanged,
    FocusChanged,
}

#[derive(Clone)]
pub(super) struct Visit {
    path: Arc<str>,
    saved: Option<Arc<Saved>>,
}

impl Visit {
    pub(super) fn new(path: &str) -> Self {
        Self {
            path: path.into(),
            saved: None,
        }
    }
}

// A different filter on the same folder is not another navigation step.
impl PartialEq for Visit {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
    }
}

struct Focus {
    path: String,
    revision: String,
    directory: bool,
}

impl Focus {
    fn new(row: &LocalEntry) -> Self {
        Self {
            path: row.path.clone(),
            revision: row.revision.clone(),
            directory: row.is_dir,
        }
    }

    fn restore(&self, view: &mut LocalBrowser) -> bool {
        let Some(i) = view.position(&self.path) else {
            return false;
        };
        view.row(i)
            .is_some_and(|r| !r.linked && self.directory == r.is_dir && self.revision == r.revision)
            && view.focus(i)
    }
}

struct Saved {
    revision: String,
    total: usize,
    pages: usize,
    order: (Column, bool),
    query: String,
    cursor: Option<Focus>,
    unfiltered: Option<Focus>,
}

impl Saved {
    fn capture(view: &LocalBrowser, child: Option<&str>) -> Option<Arc<Self>> {
        if view.failed() || view.path().is_empty() {
            return None;
        }
        let focus = |v: &LocalBrowser| v.cursor().and_then(|i| v.row(i)).map(Focus::new);
        let mut cursor = focus(view);
        if let Some(row) = child
            .filter(|path| cursor.as_ref().is_none_or(|f| f.path != *path))
            .and_then(|path| view.position(path))
            .and_then(|i| view.row(i))
            .filter(|row| row.is_dir && !row.linked)
        {
            cursor = Some(Focus::new(row));
        }
        let unfiltered = if view.query().is_empty() {
            None
        } else {
            let mut original = view.clone();
            original.search("", Scope::Folder);
            focus(&original)
        };
        Some(Arc::new(Self {
            revision: view.revision().into(),
            total: view.total(),
            pages: view.source.contents.pages.len(),
            order: (view.column(), view.descending()),
            query: view.query().into(),
            cursor,
            unfiltered,
        }))
    }

    fn restore(
        &self,
        view: &mut LocalBrowser,
        current: &impl Fn() -> bool,
    ) -> Result<LocalArrival, String> {
        view.sort(self.order.0, self.order.1);
        if let Some(entry) = &self.unfiltered {
            entry.restore(view);
        }
        if !view.search_while(&self.query, Scope::Folder, current) {
            return Err("已停止读取。".into());
        }
        view.restore_focus(None, None);
        Ok(if self.cursor.as_ref().is_some_and(|f| !f.restore(view)) {
            LocalArrival::FocusChanged
        } else {
            LocalArrival::Loaded
        })
    }
}

impl LocalBrowser {
    pub fn enter(&mut self, path: &str) -> Result<bool, String> {
        let contents = Contents::read(path)?;
        let saved = Saved::capture(self, Some(&contents.path));
        let history = Arc::make_mut(&mut self.source.history);
        history.current_mut().saved = saved;
        history.push(Visit::new(&contents.path));
        self.replace(contents, true);
        Ok(true)
    }

    pub fn can_back(&self) -> bool {
        self.source.history.previous().is_some()
    }
    pub fn can_forward(&self) -> bool {
        self.source.history.next().is_some()
    }
    pub fn history(&self) -> impl Iterator<Item = &str> {
        self.source.history.items().iter().map(|v| v.path.as_ref())
    }
    pub fn history_index(&self) -> usize {
        self.source.history.index()
    }

    pub fn up(&mut self) -> Result<bool, String> {
        self.revisit(LocalDestination::Up)
    }
    pub fn back(&mut self) -> Result<bool, String> {
        self.revisit(LocalDestination::Back)
    }
    pub fn forward(&mut self) -> Result<bool, String> {
        self.revisit(LocalDestination::Forward)
    }
    pub fn go_to(&mut self, i: usize) -> Result<bool, String> {
        self.revisit(LocalDestination::History(i))
    }

    fn revisit(&mut self, destination: LocalDestination) -> Result<bool, String> {
        Ok(self.revisit_while(destination, || true)? != LocalArrival::Stayed)
    }

    /// Restore only pages the user had already requested in this exact folder.
    /// Each continuation revalidates its cursor and directory revision. A failed
    /// read or superseded task cannot commit a partial view or change history.
    pub fn revisit_while(
        &mut self,
        destination: LocalDestination,
        current: impl Fn() -> bool,
    ) -> Result<LocalArrival, String> {
        use LocalDestination::*;
        let history = &self.source.history;
        let step = match destination {
            Back => history.previous(),
            Forward => history.next(),
            History(i) => Some(i),
            Up => None,
        };
        let (path, saved) = if destination == Up && !self.path().is_empty() {
            let parent = self.parent().unwrap_or_default();
            let state = history.items()[..history.index()]
                .iter()
                .rev()
                .find(|v| v.path.as_ref() == parent)
                .and_then(|v| v.saved.as_ref())
                .filter(|s| {
                    s.cursor
                        .as_ref()
                        .is_some_and(|f| f.path == self.path() && f.directory)
                });
            (parent, state.cloned())
        } else if let Some(visit) = step.and_then(|i| history.at(i)) {
            let state = if step == Some(history.index()) {
                Saved::capture(self, None)
            } else {
                visit.saved.clone()
            };
            (visit.path.as_ref(), state)
        } else {
            return Ok(LocalArrival::Stayed);
        };

        let check = || {
            if current() {
                Ok(())
            } else {
                Err("已停止读取。".to_owned())
            }
        };
        check()?;
        let mut contents = Contents::read(path)?;
        check()?;
        let valid = saved.as_ref().filter(|s| {
            path == contents.path && contents.revision == s.revision && contents.total == s.total
        });
        if let Some(s) = valid {
            for _ in 1..s.pages {
                if !contents.more()? {
                    return Err("文件夹已变更，请刷新后继续浏览。".into());
                }
                check()?;
            }
        }

        let mut next = self.clone();
        let history = Arc::make_mut(&mut next.source.history);
        history.current_mut().saved = Saved::capture(self, None);
        if let Some(i) = step {
            history.commit(i);
        } else {
            history.push(Visit::new(&contents.path));
        }
        next.replace(contents, true);
        check()?;
        let arrival = if let Some(state) = valid {
            state.restore(&mut next, &current)?
        } else if saved.is_some() {
            LocalArrival::FolderChanged
        } else {
            if destination == Up {
                if let Some(i) = next.position(self.path()) {
                    next.focus(i);
                }
            }
            LocalArrival::Loaded
        };
        check()?;
        *self = next;
        Ok(arrival)
    }
}
