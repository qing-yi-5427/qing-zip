//! Native batch window. The background task owns all archive/journal work.
//! The UI stores only an editable draft, the visible receipt and bounded events.
mod actions;
mod advanced;
mod draft;
mod footer;
mod history;
pub use history::HistoryProbe;
mod list;
mod outcomes;
mod picker;
mod receipt;
mod task;
mod view;

use super::{
    Control, DeepAction, DeepAttempt, DeepOptions, DeepReceipt, Entry, Event, Mode, Plan, Policy,
    Recovery, Report, Reviewed, Status, common_folder, projected_destination,
};
use crate::{
    preferences::Preferences,
    ui::{accessibility::Accessibility, *},
};
use advanced::{DeepForm, Setting, Tab};
use gpui::{prelude::*, *};
use qzip_core::engine::deep_extract::Settings;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{collections::HashMap, sync::Arc};
use task::Outcome;

/// Non-secret defaults requested by the user after a completed deep extraction.
#[derive(Clone)]
pub struct DeepPreferencesChanged {
    pub smart: bool,
    pub limits: Settings,
    pub overwrite: String,
    pub open_after: bool,
    pub close_after: bool,
}

impl gpui::Global for DeepPreferencesChanged {}

/// Explicitly open the selected inputs without another deep-detection pass.
pub struct BrowseRequested(pub Vec<String>);
impl gpui::Global for BrowseRequested {}

/// Engine-confirmed list used to retire matching tabs and recent entries.
pub struct Recycled(pub Vec<String>);
impl gpui::Global for Recycled {}

/// Last completed receipt in this process. No credentials or approval tokens.
pub struct LatestBatch(pub Arc<Report>);
impl gpui::Global for LatestBatch {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    New,
    Resume,
    Failed,
    Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Confirmation {
    Discard,
    End,
    Close,
    Continue(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Add,
    Paste,
    Previous,
    EnterPath,
    AddTyped,
    FocusPath,
    Remove(usize),
    Clear,
    Pick,
    Focus(bool),
    Select(usize),
    Mode(Mode),
    Policy(Policy),
    Secret(usize),
    ApplySecret,
    Vault,
    Use(usize),
    Start,
    Approve,
    Cancel,
    Pause,
    Back,
    Edit(Edit),
    Review(usize),
    Outcomes(usize),
    OutcomeRow(usize),
    Reload,
    Backup,
    Discard,
    Confirm,
    Open(bool),
    DeepContinue,
    DeepSkip,
    DeepEnd,
    Settings(Tab),
    FocusOption(usize),
    Toggle(Setting),
    PickRecovery,
    Browse,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Task {
    Read,
    Dialog,
    Review,
    Run,
    Deep,
    Write,
}

#[derive(Default)]
struct ProgressView {
    current: Option<usize>,
    completed: usize,
    total: usize,
    text: String,
    tracker: activity::Tracker,
    latest: qzip_core::engine::Progress,
    since: Option<std::time::Instant>,
    outcomes: HashMap<usize, Entry>,
}

struct BatchWindow {
    t: Palette,
    hwnd: isize,
    root: FocusHandle,
    ax: Accessibility<Action>,
    generation: u64,
    scroll: UniformListScrollHandle,
    list_scroll: ScrollArea,
    details_scroll: ScrollArea,
    options_scroll: ScrollArea,
    limits_scroll: ScrollArea,
    preferred_mode: Mode,
    show_previous: bool,
    typing_path: bool,
    path_entry: Entity<Field>,
    selected: usize,
    theme: ToolTheme,
    default_policy: Policy,
    deep_form: DeepForm,
    edit: Option<Edit>,
    mode: Mode,
    policy: Policy,
    inputs: Arc<Vec<String>>,
    destination: Entity<Field>,
    suggested: String,
    secret: Entity<Field>,
    secret_index: Option<usize>,
    passwords: HashMap<usize, String>,
    vault: Option<picker::Picker>,
    report: Option<Arc<Report>>,
    past_report: bool,
    outcomes: Option<outcomes::View>,
    review: Option<Reviewed>,
    task: Option<Task>,
    control: Control,
    progress: ProgressView,
    confirmation: Option<Confirmation>,
    damaged: bool,
    blocked: bool,
    notice: String,
}

/// Use this form when the caller provides a resolved palette only.
pub fn open(initial: Vec<String>, t: Palette, cx: &mut App) -> anyhow::Result<()> {
    create(initial, t, None, Mode::Test, false, cx)
}

/// The workspace can also propagate its current appearance and extraction limits.
pub fn open_with_preferences(
    initial: Vec<String>,
    t: Palette,
    prefs: &Preferences,
    cx: &mut App,
) -> anyhow::Result<()> {
    create(initial, t, Some(prefs), Mode::Test, false, cx)
}

pub fn open_deep(
    initial: Vec<String>,
    t: Palette,
    prefs: &Preferences,
    cx: &mut App,
) -> anyhow::Result<()> {
    create(initial, t, Some(prefs), Mode::Deep, false, cx)
}

pub fn open_latest(t: Palette, prefs: &Preferences, cx: &mut App) -> anyhow::Result<()> {
    create(vec![], t, Some(prefs), Mode::Test, true, cx)
}

// Route a retained folder back to its owner. Never create a second manager
// for a live engine session or infer that an old directory is resumable.
fn session_window(session: u64, cx: &App) -> Option<WindowHandle<BatchWindow>> {
    cx.windows()
        .into_iter()
        .filter_map(|w| w.downcast::<BatchWindow>())
        .find(|handle| {
            handle.read(cx).is_ok_and(|v| {
                v.task.is_none()
                    && v.group()
                        .is_some_and(|r| r.session == session && !r.closed && !r.finished)
            })
        })
}

pub fn owns_session(session: u64, cx: &App) -> bool {
    session_window(session, cx).is_some()
}

pub fn restore_session(session: u64, cx: &mut App) -> bool {
    session_window(session, cx).is_some_and(|window| {
        window
            .update(cx, |_, w, cx| crate::ui::restore(w, cx))
            .is_ok()
    })
}

fn create(
    initial: Vec<String>,
    t: Palette,
    prefs: Option<&Preferences>,
    preferred_mode: Mode,
    show_previous: bool,
    cx: &mut App,
) -> anyhow::Result<()> {
    let height = (320. + initial.len().min(6) as f32 * 59.).clamp(518., 648.);
    let bounds = Bounds::centered(None, size(px(804.), px(height)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(658.), px(498.))),
        titlebar: Some(TitlebarOptions {
            title: Some("批量处理 · qing-zip".into()),
            ..Default::default()
        }),
        show: false,
        focus: false,
        ..Default::default()
    };
    let material = prefs.map_or_else(|| "solid".into(), |p| p.material.clone());
    let policy = match prefs.map(|p| p.overwrite.as_str()) {
        Some("rename") => Policy::Rename,
        Some("skip") => Policy::Skip,
        _ => Policy::Error,
    };
    let initial_prefs = prefs.cloned().unwrap_or_default();
    let window = cx.open_window(options, move |w, cx| {
        let hwnd = match HasWindowHandle::window_handle(w).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
        let (ax, requests) = Accessibility::<Action>::new(hwnd);
        let suggested = common_folder(&initial).unwrap_or_default();
        let destination = Field::new(cx, suggested.clone(), "选择保存位置", false, t);
        let deep_form = DeepForm::new(initial_prefs, t, cx);
        let path_entry = Field::new(cx, "", "输入压缩包的完整路径", false, t);
        let secret = Field::new(cx, "", "输入已知密码", true, t);
        for field in [&destination, &secret, &path_entry] {
            field.update(cx, |field, _| field.inline());
        }
        cx.new(|cx: &mut Context<BatchWindow>| {
            let theme = ToolTheme::attach(hwnd, t, &material, cx);
            let root = cx.focus_handle();
            w.focus(&root);
            let weak = cx.weak_entity();
            w.on_window_should_close(cx, move |_, cx| {
                weak.update(cx, |v, cx| v.can_close(cx)).unwrap_or(true)
            });
            cx.subscribe_in(&path_entry, w, |v, _, event, w, cx| match event {
                FieldEvent::Submit => v.act(Action::AddTyped, w, cx),
                FieldEvent::Escape => v.act(Action::Back, w, cx),
                FieldEvent::Changed => cx.notify(),
            })
            .detach();
            cx.subscribe_in(&destination, w, |v, _, event, w, cx| match event {
                FieldEvent::Changed => cx.notify(),
                FieldEvent::Escape | FieldEvent::Submit => w.focus(&v.root),
            })
            .detach();
            for field in &deep_form.fields {
                cx.subscribe_in(field, w, |v, _, event, w, _| {
                    if matches!(event, FieldEvent::Submit | FieldEvent::Escape) {
                        w.focus(&v.root);
                    }
                })
                .detach();
            }
            cx.subscribe_in(&secret, w, |v, _, event, w, cx| match event {
                FieldEvent::Submit if v.deep_form.tab.is_some() => w.focus(&v.root),
                FieldEvent::Submit => v.act(
                    if v.secret_index.is_some() {
                        Action::ApplySecret
                    } else {
                        Action::DeepContinue
                    },
                    w,
                    cx,
                ),
                FieldEvent::Escape => v.act(Action::Back, w, cx),
                FieldEvent::Changed => cx.notify(),
            })
            .detach();
            cx.spawn_in(w, async move |this, cx| {
                while let Ok(request) = requests.recv().await {
                    if this
                        .update_in(cx, |v, w, cx| {
                            let Some(event) = request else {
                                cx.notify();
                                return;
                            };
                            if let Some(action) = v.ax.command(&event, w, cx) {
                                if event.action == accesskit::Action::Focus
                                    && !matches!(
                                        action,
                                        Action::Focus(_)
                                            | Action::FocusOption(_)
                                            | Action::FocusPath
                                    )
                                {
                                    return;
                                }
                                v.act(action, w, cx)
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            let mut view = BatchWindow {
                t,
                hwnd,
                root,
                ax,
                generation: 0,
                scroll: UniformListScrollHandle::new(),
                list_scroll: Default::default(),
                details_scroll: Default::default(),
                options_scroll: Default::default(),
                limits_scroll: Default::default(),
                preferred_mode,
                show_previous,
                typing_path: false,
                path_entry,
                selected: 0,
                theme,
                default_policy: policy,
                deep_form,
                edit: Some(Edit::New),
                mode: preferred_mode,
                policy,
                inputs: Arc::new(initial),
                destination,
                suggested,
                secret,
                secret_index: None,
                passwords: HashMap::new(),
                vault: None,
                report: None,
                past_report: false,
                outcomes: None,
                review: None,
                task: None,
                control: Control::default(),
                progress: ProgressView::default(),
                confirmation: None,
                damaged: false,
                blocked: false,
                notice: String::new(),
            };
            view.reload(w, cx);
            view
        })
    })?;
    window.update(cx, |_, w, cx| crate::ui::present(w, bounds, cx))?;
    Ok(())
}

impl BatchWindow {
    fn can_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.task.is_some() {
            self.notice = if matches!(self.task, Some(Task::Run | Task::Deep | Task::Review)) {
                "任务正在运行。请先停止或取消当前操作。".into()
            } else {
                "请等当前操作结束后再关闭。".into()
            };
            cx.notify();
            return false;
        }
        if self
            .report
            .as_ref()
            .is_some_and(|r| r.active_deep().is_some())
        {
            self.confirmation = Some(Confirmation::End);
            cx.notify();
            return false;
        }
        if self
            .report
            .as_ref()
            .is_some_and(|r| r.summary.pending > 0 && !r.is_saved())
        {
            self.outcomes = None;
            self.confirmation = Some(Confirmation::Close);
            cx.notify();
            return false;
        }
        true
    }
}

impl Drop for BatchWindow {
    fn drop(&mut self) {
        if self.task.is_some() {
            self.control.cancel();
        }
    }
}
