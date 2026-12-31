//! The window owns navigation, dialogs and job receipts. Engine code never
//! receives a reference to GPUI or a window-specific callback.
mod accessibility;
mod actions;
mod chrome;
mod commands;
mod directory;
mod dragging;
mod file_label;
mod forms;
mod image;
use self::image::is_image;
mod jobs;
mod motion;
mod navigation;
mod notice;
mod pages;
mod popup;
mod sessions;
mod shell_queue;
pub(crate) mod startup;
mod workbench;

use accessibility::Accessibility;
use actions::Action;
use forms::Form;
use gpui::{prelude::*, *};
use jobs::{Intent, Job};
use navigation::{Nav, Tab};
use qzip_core::{
    engine::{EngineOptions, Progress},
    operations::Request,
};
use popup::{Menu, Popup};
use qing_desktop::{self as desktop, instance};
use qing_model::{Browser, Column, Move, Scope};
use qing_zip::{
    dispatch::{self, Loaded, Output, Ticket, request},
    preferences::{Preferences, Scheme, Store, isolated},
    ui::*,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::Value;
use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Home,
    Archive,
    Tools,
    Jobs,
    Settings,
    Recent,
}

struct Work {
    root: FocusHandle,
    hwnd: isize,
    t: Palette,
    motion: motion::Motion,
    prefs: Preferences,
    store: Store,
    settings_problem: Option<String>,
    ax: Accessibility,
    shell: bool,
    shell_size: (u16, u16),
    admission: Option<startup::Admission>,
    page: Page,
    active: Option<u64>,
    tabs: Vec<Tab>,
    pending: navigation::OpenQueue,
    deliveries: Option<instance::Deliveries>,
    picking_archives: bool,
    shell_inputs: VecDeque<Vec<String>>,
    partial_groups: VecDeque<instance::PartialCompression>,
    launch_issues: VecDeque<String>,
    shell_queue: shell_queue::Queue,
    next_id: u64,
    jobs: Vec<Job>,
    cancelled_review: Option<jobs::CancelledReview>,
    form: Option<Form>,
    // A reopened sheet can take over a still-running manual version check.
    pending_update_form: Option<u64>,
    popup: Option<Popup>,
    menu_anchors: popup::Anchors,
    filters: Option<workbench::Filters>,
    find_focused: bool,
    notice_sequence: u64,
    toast: Option<notice::Notice>,
    title: String,
    width: f32,
    height: f32,
    sidebar: f32,
    closing: bool,
    /// Only jobs active when the current cancel-and-exit prompt opened.
    closing_jobs: Vec<u64>,
    session_flow: sessions::SessionFlow,
    hidden_for_tools: bool,
    /// While recent tasks are open, Escape belongs to the panel. Restore the
    /// originating control on dismissal, including the live search selection.
    panel_return: Option<Box<qing_zip::ui::accessibility::SavedFocus>>,
    tree_cursor: Option<usize>,
    last_extraction_choice: u64,
    extraction_close: jobs::CloseGroup,
    tab_strip: Option<FocusHandle>,
    /// Do not reopen a path hint over a keyboard interaction while the
    /// pointer is still parked at the last tab click.
    tab_hint_dismissed: Option<(u64, Point<Pixels>)>,
    tabs_scroll: std::cell::LazyCell<ScrollHandle>,
    home_scroll: std::cell::LazyCell<ScrollArea>,
    recent_scroll: std::cell::LazyCell<ScrollArea>,
    sidebar_scroll: std::cell::LazyCell<ScrollArea>,
    settings_scroll: std::cell::LazyCell<ScrollArea>,
    tools_scroll: std::cell::LazyCell<ScrollArea>,
    jobs_scroll: std::cell::LazyCell<ScrollArea>,
    activity_scroll: std::cell::LazyCell<ScrollArea>,
    scale: f32,
    drag: dragging::Gesture,
    gallery: self::image::Gallery,
    scroll_drag: std::rc::Rc<std::cell::Cell<Option<f32>>>,
}

fn window_handle(window: &Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

pub fn open(
    cx: &mut App,
    settings: (Store, Preferences, Option<String>),
    shell: bool,
    admission: startup::Admission,
    ready: async_channel::Receiver<()>,
    incoming: async_channel::Receiver<()>,
    deliveries: Option<instance::Deliveries>,
) -> anyhow::Result<()> {
    let quick = shell
        && std::env::args()
            .nth(1)
            .is_some_and(|a| a.contains("extract"));
    let (w, h, minw, minh) = if quick {
        (526., 258., 430., 236.)
    } else if shell {
        (632., 584., 480., 236.)
    } else {
        (1120., 780., 720., 490.)
    };
    let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
    let config = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(minw), px(minh))),
        titlebar: Some(TitlebarOptions {
            title: Some("qing-zip".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        // Install the UI Automation provider before the first WM_SHOWWINDOW.
        show: false,
        focus: false,
        ..Default::default()
    };
    crate::launch_time::mark("opening_window");
    let handle = cx.open_window(config, move |window, cx| {
        crate::launch_time::mark("building_view");
        if crate::launch_time::active() {
            window.on_next_frame(|_, _| crate::launch_time::mark("first_frame_callback"));
        }
        let (store, prefs, notice) = settings;
        qing_zip::preferences::set_add_preserve(prefs.add_preserve, cx);
        if !shell {
            publish_appearance(&prefs, cx);
        }
        let t = Palette::resolve(prefs.theme, window.appearance());
        let hwnd = window_handle(window);
        let _ = desktop::appearance::set_appearance(hwnd, t.dark, t.material(&prefs.material));
        crate::launch_time::mark("appearance_ready");
        let (ax, actions) = Accessibility::new(hwnd);
        crate::launch_time::mark("accessibility_ready");
        cx.new(|cx: &mut Context<Work>| {
            observe_system(hwnd, cx);
            let root = cx.focus_handle();
            if !shell {
                cx.observe_window_bounds(window, Work::window_visibility)
                    .detach();
            }
            cx.observe_window_activation(window, move |view, w, cx| {
                if !w.is_window_active() {
                    cx.stop_active_drag(w);
                }
                if !shell {
                    view.window_visibility(w, cx);
                }
            })
            .detach();
            window.focus(&root);
            let this = cx.weak_entity();
            window.on_window_should_close(cx, move |window, cx| {
                this.update(cx, |v, cx| v.request_close(window, cx))
                    .unwrap_or(true)
            });
            let filters = (!shell).then(|| workbench::Filters::attach(window, cx, t));
            if shell {
                crate::launch_time::mark("shell_ready");
            }
            let receives_launches = deliveries.is_some();
            cx.spawn_in(window, async move |this, cx| {
                let prepared = ready.recv().await.is_ok();
                let _ = this.update_in(cx, |v, w, cx| {
                    crate::launch_time::mark("startup_drained");
                    v.claim_startup(w, cx);
                    if prepared {
                        v.drain(w, cx);
                    } else {
                        v.startup_problem("无法读取启动请求。".into(), w, cx);
                    }
                });
                if !receives_launches {
                    return;
                }
                while incoming.recv().await.is_ok() {
                    if this
                        .update_in(cx, |v, w, cx| {
                            v.show_owner(w, cx);
                            v.drain(w, cx);
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            let errors = store.errors.clone();
            cx.spawn(async move |this, cx| {
                while let Ok(error) = errors.recv().await {
                    if this.update(cx, |v, cx| v.notify(error, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(action) = actions.recv().await {
                    if this
                        .update_in(cx, |v, w, cx| v.access(action, w, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            let shell_queue = shell_queue::Queue::for_settings(store.loaded);
            let mut work = Work {
                root,
                hwnd,
                t,
                prefs,
                store,
                settings_problem: notice,
                ax,
                shell,
                shell_size: (w as u16, h as u16),
                admission: shell.then_some(admission),
                page: Page::Home,
                active: None,
                tabs: vec![],
                pending: Default::default(),
                deliveries,
                picking_archives: false,
                shell_inputs: VecDeque::new(),
                partial_groups: VecDeque::new(),
                launch_issues: VecDeque::new(),
                shell_queue,
                next_id: 1,
                jobs: vec![],
                cancelled_review: None,
                form: None,
                pending_update_form: None,
                popup: None,
                menu_anchors: Default::default(),
                filters,
                find_focused: false,
                motion: Default::default(),
                notice_sequence: 0,
                toast: None,
                title: "qing-zip".into(),
                width: w,
                height: h,
                sidebar: 198.,
                closing: false,
                closing_jobs: Vec::new(),
                session_flow: Default::default(),
                hidden_for_tools: false,
                panel_return: None,
                tree_cursor: None,
                last_extraction_choice: 0,
                extraction_close: Default::default(),
                tab_strip: (!shell).then(|| cx.focus_handle().tab_stop(true).tab_index(0)),
                tab_hint_dismissed: None,
                tabs_scroll: std::cell::LazyCell::new(ScrollHandle::new),
                home_scroll: std::cell::LazyCell::new(ScrollArea::default),
                recent_scroll: std::cell::LazyCell::new(ScrollArea::default),
                sidebar_scroll: std::cell::LazyCell::new(ScrollArea::default),
                settings_scroll: std::cell::LazyCell::new(ScrollArea::default),
                tools_scroll: std::cell::LazyCell::new(ScrollArea::default),
                jobs_scroll: std::cell::LazyCell::new(ScrollArea::default),
                activity_scroll: std::cell::LazyCell::new(ScrollArea::default),
                scale: window.scale_factor(),
                drag: Default::default(),
                gallery: Default::default(),
                scroll_drag: Default::default(),
            };
            if work.settings_problem.is_some() {
                work.announce(notice::READ_ONLY, cx);
            }
            crate::launch_time::mark("view_built");
            work
        })
    })?;
    crate::launch_time::mark("window_returned");
    handle.update(cx, |_, w, cx| present(w, bounds, cx))?;
    crate::launch_time::mark("present_scheduled");
    if !shell {
        // The primary workspace owns the pipe receiver, settings subscriptions
        // and nested session leases. Keep those alive for independent tools.
        cx.on_window_closed(move |cx| {
            if cx.windows().len() != 1 {
                return;
            }
            cx.defer(move |cx| {
                let _ = handle.update(cx, |v, w, cx| {
                    if v.hidden_for_tools && cx.windows().len() == 1 {
                        if v.request_close(w, cx) {
                            w.remove_window();
                        } else {
                            v.show_owner(w, cx);
                        }
                    }
                });
            });
        })
        .detach();
    }
    Ok(())
}

impl Work {
    fn show_owner(&mut self, w: &Window, cx: &App) {
        self.hidden_for_tools = false;
        restore(w, cx);
    }
    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
    fn tab(&self) -> Option<&Tab> {
        self.tabs.iter().find(|tab| Some(tab.id) == self.active)
    }
    fn tab_mut(&mut self) -> Option<&mut Tab> {
        let active = self.active;
        self.tabs.iter_mut().find(|tab| Some(tab.id) == active)
    }
    fn browsing(&self) -> bool {
        self.page == Page::Archive && self.tab().is_some()
    }
    fn focus_list(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        w.focus(&self.root);
        self.tree_cursor = None;
        cx.notify();
    }
    fn save(&self) {
        self.store.save(&self.prefs);
    }
    fn background<T: Send + 'static>(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
        finish: impl FnOnce(&mut Work, T, &mut Window, &mut Context<Work>) + 'static,
    ) {
        let owner = self.form.as_ref().map(|f| f.id);
        let task = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(window, async move |this, cx| {
            let value = task.await;
            let _ = this.update_in(cx, |v, w, cx| {
                if v.closing {
                    return;
                }
                match value {
                    Ok(value) => finish(v, value, w, cx),
                    Err(e) if owner == v.form.as_ref().map(|f| f.id) && !v.writing() => {
                        v.error(e, cx)
                    }
                    Err(e) => v.notify(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn error(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        let error = error.into();
        if let Some(form) = self.form.as_mut().filter(|f| !f.writing) {
            form.error = error;
            form.busy = false;
            cx.notify();
        } else {
            self.notify(error, cx);
        }
    }
}

impl Render for Work {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Palette::resolve(self.prefs.theme, w.appearance());
        if t != self.t {
            self.t = t;
            let _ = desktop::appearance::set_appearance(
                self.hwnd,
                t.dark,
                t.material(&self.prefs.material),
            );
            if let Some(filters) = &self.filters {
                filters.files.update(cx, |f, c| f.theme(t, c));
                filters.tools.update(cx, |f, c| f.theme(t, c));
            }
            if let Some(form) = &self.form {
                form.theme(t, cx);
            }
        }
        self.width = w.viewport_size().width.into();
        self.height = w.viewport_size().height.into();
        self.scale = w.scale_factor();
        self.sidebar = if self.width < 890. { 165. } else { 198. };
        let title = self
            .tab()
            .filter(|_| self.browsing())
            .map(|tab| format!("{} — qing-zip", tab.title.label))
            .unwrap_or_else(|| "qing-zip".into());
        if title != self.title {
            w.set_window_title(&title);
            self.title = title;
        }
        if let Some(filters) = &self.filters {
            let interactive = self.scope_active(0);
            Field::set_tab_stop(&filters.files, interactive, cx);
            Field::set_tab_stop(&filters.tools, interactive, cx);
            self.find_focused =
                filters.files.read(cx).focused(w) || filters.tools.read(cx).focused(w);
            self.gallery_context(w, cx);
        } else {
            self.fit_shell(w, cx);
        }
        if !self.shell
            && self.motion.update(
                self.page,
                self.active,
                self.show_sidebar(),
                self.form.is_some(),
                self.prefs.reduce_motion || t.high_contrast,
            )
        {
            w.request_animation_frame();
        }
        self.ax.begin();
        self.menu_anchors.begin();
        let mut root = base(t)
            .track_focus(&self.root)
            .key_context("Workspace")
            .tab_group()
            // An incoming file drag takes precedence over the focused
            // field and modal. Escape once must not also close a draft.
            .capture_key_down(|e, w, cx| {
                if e.keystroke.key == "escape" && cx.stop_active_drag(w) {
                    cx.stop_propagation();
                    w.prevent_default();
                }
            })
            .on_key_down(cx.listener(Self::key))
            .when_some(self.tab_hint_dismissed, |root, (_, origin)| {
                root.on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| {
                    if e.position != origin && v.tab_hint_dismissed.take().is_some() {
                        cx.notify();
                    }
                }))
            })
            .on_mouse_move(cx.listener(Self::move_gesture))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release_gesture))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release_gesture))
            .on_drop(cx.listener(|v, d: &ExternalPaths, w, cx| {
                v.external_drop(forms::DropZone::Surface, d, w, cx)
            }))
            .child(self.titlebar(w, cx));
        if self.shell {
            root = root.child(self.compact(w, cx));
        } else {
            let mut content = div().flex().flex_row().flex_1().min_h_0().w_full();
            if self.show_sidebar() {
                content = content.child(self.sidebar(w, cx));
            }
            let body = match self.page {
                Page::Archive if self.tab().is_some() => self.directory(cx).into_any_element(),
                Page::Jobs => self.history(cx).into_any_element(),
                Page::Tools => self.tools(w, cx).into_any_element(),
                Page::Settings if self.scope_active(0) => self
                    .ax
                    .form_body(
                        &self.settings_scroll.handle,
                        w.focused(cx),
                        w.viewport_size(),
                        || self.settings(cx),
                    )
                    .into_any_element(),
                Page::Settings => self.settings(cx).into_any_element(),
                Page::Recent => self.recent(w, cx).into_any_element(),
                _ => self.home(w, cx).into_any_element(),
            };
            content = content.child(col().flex_1().overflow_hidden().child(body));
            root = root.child(content);
            if self.prefs.status || self.running() > 0 {
                root = root.child(self.status(cx));
            }
        }
        if self.panel_return.is_some() && self.form.is_none() {
            root = root.child(self.task_panel(cx));
        }
        if let Some(form) = &self.form {
            root = root.child(self.draw_form(form, w, cx));
        }
        if let Some(menu) = &self.popup {
            root = root.child(self.draw_menu(menu, cx));
        }
        if let Some(notice) = self.draw_notice(cx) {
            root = root.child(notice);
        }
        root.child(self.ax.finish(w, cx))
    }
}
