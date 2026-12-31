//! The destination textbox is not an input to smart layout. Project each
//! distinct scope once, independently of typing, and bind every result to
//! its original form, listing and selection. The extractor still computes
//! and verifies its own complete output plan when actually submitted.
use super::*;
use std::collections::btree_map::Entry;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Layout {
    Direct,
    All,
    Folder { smart: bool },
    Selection { smart: bool },
    Deep,
}

enum Offset {
    Loading,
    Ready(Result<String, String>),
}

#[derive(Default)]
struct Offsets(BTreeMap<Layout, Offset>);

fn absolute(base: String) -> Result<String, String> {
    if !Path::new(&base).is_absolute() {
        return Err("请选择目标文件夹的完整路径。".into());
    }
    Ok(base)
}

impl Offsets {
    fn begin(&mut self, layout: Layout) -> bool {
        if layout == Layout::Direct {
            return false;
        }
        if let Entry::Vacant(entry) = self.0.entry(layout) {
            entry.insert(Offset::Loading);
            return true;
        }
        false
    }

    fn resolve(&self, layout: Layout, base: String) -> Result<Option<String>, String> {
        let base = absolute(base)?;
        if layout == Layout::Direct {
            return Ok(Some(base));
        }
        match self.0.get(&layout) {
            Some(Offset::Ready(Ok(relative))) if relative.is_empty() => Ok(Some(base)),
            Some(Offset::Ready(Ok(relative))) => Ok(Some(
                Path::new(&base)
                    .join(relative)
                    .to_string_lossy()
                    .into_owned(),
            )),
            Some(Offset::Ready(Err(error))) => Err(error.clone()),
            _ => Ok(None),
        }
    }
}

/// An estimate can be unavailable while the actual extractor can still
/// re-plan. Only reject submission for a missing/invalid path or stale tab.
pub(in crate::app::forms) enum Estimate {
    Pending,
    Path(String),
    Invalid(String),
    Unavailable(String),
    Changed,
}

const STALE: &str = "目录或选择已变化，请重新打开解压面板。";

impl Estimate {
    pub(in crate::app::forms) fn label(&self) -> &str {
        match self {
            Self::Pending => "正在计算…",
            Self::Path(s) | Self::Invalid(s) | Self::Unavailable(s) => s,
            Self::Changed => STALE,
        }
    }
}

pub(in crate::app::forms) struct Location {
    pub(super) source: navigation::Target,
    pub(super) origin: String,
    offsets: Offsets,
    estimate: Estimate,
}

impl Location {
    pub(super) fn new(source: navigation::Target, origin: String) -> Self {
        Self {
            source,
            origin,
            offsets: Offsets::default(),
            estimate: Estimate::Pending,
        }
    }
}

impl Form {
    fn extraction_layout(&self) -> Layout {
        if self.checked("deep") {
            Layout::Deep
        } else {
            let smart = self.checked("smart");
            match self.get("range") {
                "folder" => Layout::Folder { smart },
                "selection" => Layout::Selection { smart },
                _ if smart => Layout::All,
                _ => Layout::Direct,
            }
        }
    }

    pub(in crate::app::forms) fn destination(&self, cx: &App) -> Result<String, String> {
        absolute(self.path("dest", cx)?)
    }

    pub(super) fn projected(
        &self,
        active: Option<navigation::Target>,
        cx: &App,
    ) -> Result<Option<String>, String> {
        let plan = self
            .location
            .as_deref()
            .filter(|p| Some(p.source) == active)
            .ok_or(STALE)?;
        plan.offsets
            .resolve(self.extraction_layout(), self.path("dest", cx)?)
    }

    pub(in crate::app::forms) fn estimate(&self, active: Option<navigation::Target>) -> &Estimate {
        match self.location.as_deref() {
            Some(p) if Some(p.source) == active => &p.estimate,
            _ => &Estimate::Changed,
        }
    }

    pub(in crate::app::forms) fn invalid_destination(
        &self,
        active: Option<navigation::Target>,
    ) -> bool {
        matches!(self.kind, FormType::Extract)
            && matches!(
                self.estimate(active),
                Estimate::Invalid(_) | Estimate::Changed
            )
    }

    pub(in crate::app::forms) fn inactive_shortcut(
        &self,
        action: &Action,
        active: Option<navigation::Target>,
    ) -> Option<Key> {
        if !matches!(self.kind, FormType::Extract) {
            return self.folder_shortcut(action);
        }
        match action {
            Action::Dialog("copy-dest") if !matches!(self.estimate(active), Estimate::Path(_)) => {
                Some("copy-dest")
            }
            Action::Dialog(key @ ("conflicts" | "subfolders" | "up"))
                if self.invalid_destination(active) =>
            {
                Some(key)
            }
            _ => None,
        }
    }

    fn refresh_location(&mut self, active: Option<navigation::Target>, cx: &App) {
        let estimate = match self.projected(active, cx) {
            Ok(Some(path)) if self.checked("deep") => {
                Estimate::Path(format!("{}（遇重名编号）", caption(&path)))
            }
            Ok(Some(path)) => Estimate::Path(caption(&path)),
            Ok(None) => Estimate::Pending,
            Err(reason) if self.destination(cx).is_err() => Estimate::Invalid(reason),
            Err(reason) => Estimate::Unavailable(reason),
        };
        if let Some(plan) = &mut self.location {
            plan.estimate = estimate;
        }
    }
}

impl Work {
    pub(in crate::app::forms) fn active_listing(&self) -> Option<navigation::Target> {
        self.tab()
            .filter(|t| !t.stale && !t.pending)
            .map(Tab::target)
    }

    pub(super) fn estimate_location(&mut self, w: &Window, cx: &mut Context<Self>) {
        let active = self.active_listing();
        let Some(form) = self.form.as_mut() else {
            return;
        };
        let (id, layout) = (form.id, form.extraction_layout());
        let start = form
            .location
            .as_deref_mut()
            .is_some_and(|plan| Some(plan.source) == active && plan.offsets.begin(layout));
        form.refresh_location(active, cx);
        if !start {
            return;
        }
        let Some(tab) = self.tab() else { return };
        let path = tab.path.clone();
        let calc = if layout == Layout::Deep {
            cx.background_executor()
                .spawn(async move { desktop::project_extraction(path, true, vec![], None) })
        } else {
            let b = tab.browser().clone();
            cx.background_executor().spawn(async move {
                let (selected, smart) = match layout {
                    Layout::All => (vec![], true),
                    Layout::Folder { smart } if !b.folder().is_empty() => {
                        (vec![b.folder().to_owned()], smart)
                    }
                    Layout::Selection { smart: false } if b.selection_len() > 1 => {
                        return Ok(String::new());
                    }
                    Layout::Selection { smart } if b.selection_len() > 0 => {
                        b.check_paths()?;
                        (b.selected_names(), smart)
                    }
                    _ => return Err("当前选择无效，请重新选择。".into()),
                };
                qzip_core::operations::projected_listing_output(&path, b.entries(), selected, smart)
            })
        };
        cx.spawn_in(w, async move |this, cx| {
            let result = calc.await;
            let _ = this.update(cx, |v, cx| {
                let current = v.active_listing();
                let Some(form) = v.form.as_mut().and_then(|form| form.find_mut(id)) else {
                    return;
                };
                let Some(plan) = form
                    .location
                    .as_deref_mut()
                    .filter(|p| Some(p.source) == active)
                else {
                    return;
                };
                plan.offsets.0.insert(layout, Offset::Ready(result));
                // A late result for another scope stays available for a
                // future switch back. Read the most recent textbox now.
                if form.extraction_layout() == layout {
                    form.refresh_location(current, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Layout, Offset, Offsets};
    use std::path::PathBuf;

    #[test]
    fn typing_reuses_pending_and_ready_previews_and_keeps_scopes_separate() {
        let mut offsets = Offsets::default();
        let base = std::env::temp_dir().join("目标目录");
        let destination = || base.display().to_string();
        assert!(!offsets.begin(Layout::Direct));
        assert_eq!(
            offsets.resolve(Layout::Direct, destination()),
            Ok(Some(destination()))
        );
        for layout in [
            Layout::Selection { smart: false },
            Layout::Folder { smart: false },
            Layout::All,
            Layout::Folder { smart: true },
            Layout::Selection { smart: true },
            Layout::Deep,
        ] {
            assert!(offsets.begin(layout));
            for _ in 0..32 {
                assert!(!offsets.begin(layout));
                assert_eq!(offsets.resolve(layout, destination()), Ok(None));
            }
        }
        for (layout, name) in [
            (Layout::Selection { smart: true }, "选中"),
            (Layout::Selection { smart: false }, "直接选中"),
            (Layout::Folder { smart: false }, "直接目录"),
            (Layout::Deep, "内层"),
            (Layout::All, "整包"),
            (Layout::Folder { smart: true }, ""),
        ] {
            offsets.0.insert(layout, Offset::Ready(Ok(name.into())));
        }
        for i in 0..128 {
            let target = base.join(format!("新目标{i}"));
            let current = || target.display().to_string();
            for (layout, name) in [
                (Layout::Selection { smart: true }, "选中"),
                (Layout::Selection { smart: false }, "直接选中"),
                (Layout::Folder { smart: false }, "直接目录"),
                (Layout::Deep, "内层"),
                (Layout::All, "整包"),
                (Layout::Folder { smart: true }, ""),
            ] {
                assert!(!offsets.begin(layout));
                let actual = offsets.resolve(layout, current()).unwrap().unwrap();
                assert_eq!(PathBuf::from(actual), target.join(name));
            }
        }
        assert_eq!(offsets.0.len(), 6);
    }

    #[test]
    fn invalid_locations_and_failed_scopes_never_return_a_previous_path() {
        let mut offsets = Offsets::default();
        offsets
            .0
            .insert(Layout::All, Offset::Ready(Ok("one".into())));
        offsets.0.insert(
            Layout::Selection { smart: true },
            Offset::Ready(Err("invalid".into())),
        );
        assert!(offsets.resolve(Layout::All, String::new()).is_err());
        assert!(offsets.resolve(Layout::Direct, "relative".into()).is_err());
        let base = std::env::temp_dir().display().to_string();
        assert_eq!(
            offsets.resolve(Layout::Selection { smart: true }, base),
            Err("invalid".into())
        );
    }
}
