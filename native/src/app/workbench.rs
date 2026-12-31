//! Workspace-only search editors and subscriptions. Compact shell jobs
//! share dialogs and job control without allocating workspace entities,
//! observing other tool windows or servicing the primary-instance inbox.
use super::*;

pub(super) struct Filters {
    pub files: Entity<Field>,
    pub tools: Entity<Field>,
}

impl Filters {
    pub fn attach(window: &mut Window, cx: &mut Context<Work>, t: Palette) -> Self {
        crate::launch_time::mark("workbench_controls");
        let search = Field::new(cx, "", "搜索名称或路径", false, t);
        let tool_search = Field::new(cx, "", "搜索工具", false, t);
        for entity in [&search, &tool_search] {
            entity.update(cx, |field, _| field.workspace_filter());
            let focus = entity.focus_handle(cx);
            cx.on_focus(&focus, window, |_, _, cx| cx.notify()).detach();
            cx.on_blur(&focus, window, |_, _, cx| cx.notify()).detach();
        }
        cx.subscribe_in(&search, window, |v, field, event, window, cx| match event {
            FieldEvent::Changed => v.search_text(field.read(cx).value().to_owned(), cx),
            FieldEvent::Escape => {
                v.clear_search(window, cx);
            }
            FieldEvent::Submit => {
                v.focus_search_result(window, cx);
            }
        })
        .detach();
        cx.subscribe_in(
            &tool_search,
            window,
            |v, field, event, window, cx| match event {
                FieldEvent::Changed => cx.notify(),
                FieldEvent::Escape if field.read(cx).value().is_empty() => {
                    v.focus_list(window, cx);
                }
                FieldEvent::Escape => v.act(Action::Clear, window, cx),
                FieldEvent::Submit => {
                    v.open_first_tool(window, cx);
                }
            },
        )
        .detach();
        cx.observe_global_in::<qing_zip::integration::EditorChanged>(window, |v, _, cx| {
            v.prefs.editor = cx
                .global::<qing_zip::integration::EditorChanged>()
                .0
                .clone();
            // The editor window already committed this value under the settings lock.
            cx.notify();
        })
        .detach();
        cx.observe_global_in::<qing_zip::batch::window::LatestBatch>(window, |_, _, cx| {
            cx.notify();
        })
        .detach();
        cx.observe_global_in::<qing_zip::batch::window::HistoryProbe>(window, |v, _, cx| {
            if v.page == Page::Jobs {
                cx.notify();
            }
        })
        .detach();
        cx.observe_global_in::<qing_zip::preferences::AccessTime>(window, |v, _, cx| {
            v.prefs.add_preserve = qing_zip::preferences::add_preserve(cx);
            v.save();
            cx.notify();
        })
        .detach();
        cx.observe_global_in::<qing_zip::batch::window::DeepPreferencesChanged>(
            window,
            |v, _, cx| {
                // A later explicit change outranks any earlier in-flight extraction.
                v.last_extraction_choice = v.id();
                let event = cx.global::<qing_zip::batch::window::DeepPreferencesChanged>();
                v.prefs.same_folder = event.smart;
                v.prefs.overwrite = match event.overwrite.as_str() {
                    "rename" => "rename",
                    "skip" => "skip",
                    _ => "error",
                }
                .into();
                v.prefs.open_after = event.open_after;
                v.prefs.close_after = event.close_after;
                v.prefs.deep_limits = event.limits.clone();
                v.prefs.deep_limits.dedicated_output = false;
                v.save();
                cx.notify();
            },
        )
        .detach();
        cx.observe_global_in::<qing_zip::batch::window::BrowseRequested>(window, |v, w, cx| {
            let paths = cx
                .global::<qing_zip::batch::window::BrowseRequested>()
                .0
                .clone();
            v.show_owner(w, cx);
            v.enqueue(paths, w, cx);
        })
        .detach();
        cx.observe_global_in::<qing_zip::batch::window::Recycled>(window, |v, w, cx| {
            let removed = cx.global::<qing_zip::batch::window::Recycled>().0.clone();
            for path in removed {
                v.forget_recycled(&path, w, cx);
            }
        })
        .detach();
        cx.observe_global_in::<dispatch::ArchiveChanged>(window, |v, w, cx| {
            v.sync_session_marks(cx);
            let path = &cx.global::<dispatch::ArchiveChanged>().0;
            let affected: Vec<_> = v
                .tabs
                .iter()
                .filter(|tab| tab.path.eq_ignore_ascii_case(path))
                .map(|tab| (tab.id, tab.codepage))
                .collect();
            for (id, cp) in affected {
                v.refresh(id, cp, w, cx);
            }
            cx.notify();
        })
        .detach();
        Self {
            files: search,
            tools: tool_search,
        }
    }
}

impl Work {
    pub(super) fn query<'a>(&self, cx: &'a App) -> &'a str {
        self.filters
            .as_ref()
            .map_or("", |f| f.files.read(cx).value())
    }

    pub(super) fn tool_query<'a>(&self, cx: &'a App) -> &'a str {
        self.filters
            .as_ref()
            .map_or("", |f| f.tools.read(cx).value())
    }

    pub(super) fn set_query(&self, text: impl Into<String>, cx: &mut App) {
        if let Some(filters) = &self.filters {
            filters.files.update(cx, |s, c| s.set(text, c));
        }
    }
}
