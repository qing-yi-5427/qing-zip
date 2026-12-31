//! Two-location file manager. The service owns all mutations and receipts.
//! Neither GPUI lists nor background probes create filesystem operations.
mod commands;
mod dialogs;
mod drag;
mod header;
mod keyboard;
mod links;
mod menu;
mod navigation;
mod pane;
mod receipt;
mod render;
mod rows;
mod sheets;
mod streams;
mod tasks;
mod transfer;
mod watch;

// Preserve Unicode whitespace in filenames and leave malformed quotes visible.
fn entered_address(input: &str) -> &str {
    let text = input.trim_ascii();
    text.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(text)
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn pane_address_keeps_unicode_spacing_and_consumes_one_pair_of_quotes() {
    assert_eq!(entered_address(" \t\"D:\\项目　\"\r\n"), "D:\\项目　");
    assert_eq!(entered_address("\u{a0}资料\u{a0}"), "\u{a0}资料\u{a0}");
    assert_eq!(entered_address("\"D:\\项目"), "\"D:\\项目");
    assert_eq!(entered_address("\"\"D:\\项目\"\""), "\"D:\\项目\"");
    assert_eq!(entered_address(" \"\" "), "");
}

pub use pane::ArchiveLocation;

use crate::{
    dispatch::{self, Control, Event, Output, Ticket},
    preferences,
    ui::*,
};
use commands::{Action, FormCmd, PaneCmd};
use dialogs::{Form, Sheet};
use gpui::{prelude::*, *};
use links::{Draft, Editor};
use menu::{Menu, Popup};
use navigation::Nav;
use qzip_core::{
    engine::{
        Progress,
        file_workspace::{self, LinkKind},
    },
    operations::Request,
};
use pane::{Pane, Place, both};
use qing_model::{Browser, Column, LocalBrowser, Move, Scope, TreeRow, workspace};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use streams::StreamCmd;
use tasks::{Intent, Running};

#[derive(Default)]
struct Notice {
    output: Option<(u64, Arc<receipt::Published>)>,
    text: String,
    warning: bool,
    lost: [usize; 2],
}

impl Notice {
    fn selection_note(&self) -> String {
        let lost = self.lost.iter().sum::<usize>();
        format!("刷新后有 {lost} 项已更改或不在列表中，已取消选择。")
    }

    fn details(&self) -> String {
        if self.text.is_empty() {
            self.selection_note()
        } else if self.lost == [0, 0] {
            self.text.clone()
        } else {
            format!("{}\n{}", self.text, self.selection_note())
        }
    }
}

struct Files {
    hwnd: isize,
    theme: ToolTheme,
    panes: [Pane; 2],
    ax: accessibility::Accessibility<Action>,
    initial: Option<ArchiveLocation>,
    active: usize,
    focus: FocusHandle,
    t: Palette,
    width: f32,
    height: f32,
    overwrite: &'static str,
    menu: Option<Popup>,
    form: Option<Form>,
    form_generation: u64,
    drafts: VecDeque<Draft>,
    running: Option<Running>,
    choosing: bool,
    notice: Option<Notice>,
    watch: u64,
}

pub fn open(initial: Option<ArchiveLocation>, t: Palette, cx: &mut App) -> anyhow::Result<()> {
    let bounds = Bounds::centered(None, size(px(1160.), px(728.)), cx);
    let config = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        show: false,
        focus: false,
        window_min_size: Some(size(px(820.), px(490.))),
        titlebar: Some(TitlebarOptions {
            title: Some("文件管理 · qing-zip".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let handle = cx.open_window(config, move |window, cx| {
        let hwnd = match window.window_handle().map(|raw| raw.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
        let (ax, actions) = accessibility::Accessibility::new(hwnd);
        cx.new(|cx: &mut Context<Files>| {
            let theme = ToolTheme::attach(hwnd, t, "solid", cx);
            let focus = cx.focus_handle();
            window.focus(&focus);
            let this = cx.weak_entity();
            window.on_window_should_close(cx, move |_, cx| {
                this.update(cx, |v, cx| v.request_close(cx)).unwrap_or(true)
            });
            let panes = [Pane::new(t, cx), Pane::new(t, cx)];
            for (i, pane) in panes.iter().enumerate() {
                for field in [&pane.path, &pane.search] {
                    let focus = field.focus_handle(cx);
                    cx.on_blur(&focus, window, |_, _, cx| cx.notify()).detach();
                    cx.on_focus(&focus, window, move |v, _, cx| {
                        if v.form.is_none() && !v.busy() {
                            v.active = i;
                            v.panes[i].tree_cursor = None;
                            cx.notify();
                        }
                    })
                    .detach();
                }
                cx.subscribe_in(
                    &pane.path,
                    window,
                    move |v, field, event, w, cx| match event {
                        FieldEvent::Submit => {
                            if v.busy() || v.form.is_some() || v.menu.is_some() {
                                return;
                            }
                            let path = entered_address(field.read(cx).value()).to_owned();
                            v.navigate(i, Nav::Folder(path), w, cx);
                            v.focus_pane(i, w, cx);
                        }
                        FieldEvent::Escape => {
                            let value = v.panes[i]
                                .location
                                .as_ref()
                                .map_or("", Place::path)
                                .to_owned();
                            field.update(cx, |f, c| f.set(value, c));
                            v.focus_pane(i, w, cx);
                        }
                        FieldEvent::Changed => {
                            v.active = i;
                            cx.notify();
                        }
                    },
                )
                .detach();
                cx.subscribe_in(
                    &pane.search,
                    window,
                    move |v, field, event, w, cx| match event {
                        FieldEvent::Changed => {
                            if v.busy() || v.form.is_some() || v.menu.is_some() {
                                return;
                            }
                            v.active = i;
                            v.navigate(i, Nav::Search(field.read(cx).value().to_owned()), w, cx);
                        }
                        FieldEvent::Escape => v.toggle_filter(i, false, w, cx),
                        FieldEvent::Submit => v.focus_pane(i, w, cx),
                    },
                )
                .detach();
            }
            cx.observe_window_activation(window, |v, w, cx| {
                v.menu = None;
                v.schedule_watch(w, cx);
                cx.notify();
            })
            .detach();
            // An existing Add dialog in the workbench can change the
            // transfer preference while the two-pane window is inactive.
            cx.observe_global_in::<preferences::AccessTime>(window, |_, _, cx| cx.notify())
                .detach();
            cx.observe_global_in::<dispatch::ArchiveChanged>(window, |v, _, cx| {
                let changed = &cx.global::<dispatch::ArchiveChanged>().0;
                if let Some(initial) = &mut v.initial
                    && workspace::same_directory(changed, &initial.path)
                {
                    initial.revision = None;
                }
                for pane in &mut v.panes {
                    if pane
                        .location
                        .as_ref()
                        .and_then(Place::archive)
                        .is_some_and(|a| workspace::same_directory(changed, &a.path))
                    {
                        pane.stale = true;
                    }
                }
                cx.notify();
            })
            .detach();
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(event) = actions.recv().await {
                    if this
                        .update_in(cx, |v, w, cx| {
                            let Some(event) = event else {
                                cx.notify();
                                return;
                            };
                            let Some(command) = v.ax.command(&event, w, cx) else {
                                return;
                            };
                            if let Some(focus) = StreamCmd::focus_request(event.action, command) {
                                v.form_command(FormCmd::Stream(focus), w, cx);
                                return;
                            }
                            if event.action == accesskit::Action::Focus
                                && let Action::Pane(i, PaneCmd::Toggle(row)) = command
                            {
                                v.focus_row(i, row, w, cx);
                                return;
                            }
                            if event.action == accesskit::Action::Focus
                                && let Action::Pane(i, PaneCmd::TreeOpen(row)) = command
                            {
                                if !v.busy()
                                    && v.form.is_none()
                                    && v.menu.is_none()
                                    && v.panes.get(i).is_some_and(|p| {
                                        p.tree_visible
                                            && !p.pending
                                            && p.location
                                                .as_ref()
                                                .and_then(|l| l.tree_row(row))
                                                .is_some()
                                    })
                                {
                                    v.focus_pane(i, w, cx);
                                    v.panes[i].tree_cursor = Some(row);
                                }
                                return;
                            }
                            if event.action == accesskit::Action::Focus && !command.focus_action() {
                                return;
                            }
                            v.act(command, w, cx);
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            Files::new(hwnd, panes, initial, focus, t, ax, theme)
        })
    })?;
    handle.update(cx, |v, w, cx| {
        let mut destination = String::new();
        if let Some(archive) = v.initial.clone() {
            if archive.display_path == archive.path {
                destination = parent(&archive.path);
            }
            v.navigate(0, Nav::Archive(Box::new(archive)), w, cx);
        } else {
            v.navigate(0, Nav::Folder(String::new()), w, cx);
        }
        v.navigate(1, Nav::Folder(destination), w, cx);
        v.schedule_watch(w, cx);
        crate::ui::present(w, bounds, cx);
    })?;
    Ok(())
}

impl Files {
    fn new(
        hwnd: isize,
        panes: [Pane; 2],
        initial: Option<ArchiveLocation>,
        focus: FocusHandle,
        t: Palette,
        ax: accessibility::Accessibility<Action>,
        theme: ToolTheme,
    ) -> Self {
        Self {
            hwnd,
            theme,
            panes,
            initial,
            ax,
            active: 0,
            focus,
            t,
            width: 1160.,
            height: 728.,
            overwrite: "error",
            menu: None,
            form: None,
            form_generation: 0,
            drafts: VecDeque::new(),
            running: None,
            choosing: false,
            notice: None,
            watch: 0,
        }
    }

    fn focus_pane(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.active = i;
        self.panes[i].tree_cursor = None;
        w.focus(&self.focus);
        cx.notify();
    }

    fn busy(&self) -> bool {
        self.running.is_some() || self.choosing
    }

    fn request_close(&mut self, cx: &mut Context<Self>) -> bool {
        Running::dismiss_read(&mut self.running);
        if self.busy() {
            self.message("请等待任务完成或先取消任务。", true, cx);
            return false;
        }
        for pane in &mut self.panes {
            pane.next();
        }
        true
    }

    fn message(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.notice = Some(Notice {
            text: text.into(),
            warning: error,
            ..Default::default()
        });
        cx.notify();
    }

    fn error(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        let text = error.into();
        if let Some(form) = &mut self.form {
            form.error = text;
            form.technical = false;
        } else {
            return self.message(text, true, cx);
        }
        cx.notify();
    }

    fn background<T: Send + 'static>(
        &self,
        w: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> T + Send + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let task = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(w, async move |this, cx| {
            let output = task.await;
            let _ = this.update_in(cx, |v, w, cx| {
                finish(v, output, w, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        for pane in &mut self.panes {
            pane.next();
        }
        if let Some(job) = &self.running {
            let _ = job.control.cancel();
        }
    }
}
