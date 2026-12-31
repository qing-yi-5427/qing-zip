//! A potential row click becomes a copy-only Windows drag after 6 logical px.
//! The service owns staging and validates the selection and archive revision.
use super::*;
use dispatch::Failure;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture};

#[derive(Default)]
pub(super) enum Gesture {
    #[default]
    Idle,
    Checking {
        target: navigation::Target,
        icons: bool,
        row: usize,
        range: qing_model::CheckRange,
    },
    Pressed {
        target: navigation::Target,
        pos: Point<Pixels>,
        row: usize,
        defer: bool,
    },
    Clicked {
        target: navigation::Target,
        row: usize,
    },
    Extracting {
        job: u64,
        token: String,
        hwnd: isize,
        cancelled: bool,
    },
    Shell,
}

impl Gesture {
    /// Windows counts clicks by time and coordinates. A new tab, folder,
    /// sort or listing may already have replaced the row at that point.
    pub(super) fn repeats(&self, target: navigation::Target, row: usize) -> bool {
        matches!(self, Self::Clicked { target: first, row: old } if *first == target && *old == row)
    }
    pub fn active(&self) -> bool {
        matches!(self, Self::Extracting { .. } | Self::Shell)
    }
    pub fn reset(&mut self) {
        *self = Self::Idle;
    }
    pub fn prepare(&mut self, job: u64, token: String, hwnd: isize) {
        *self = Self::Extracting {
            job,
            token,
            hwnd,
            cancelled: false,
        };
    }
    pub fn handoff(&mut self, id: u64, control: Option<&dispatch::Control>) -> Option<isize> {
        // A task-list cancellation can arrive after the worker detached,
        // before the UI consumes its receipt. It doesn't generate a mouse-up.
        control.filter(|c| !c.cancelling())?;
        match self {
            Self::Extracting {
                job,
                hwnd,
                cancelled: false,
                ..
            } if *job == id => {
                let hwnd = *hwnd;
                *self = Self::Shell;
                Some(hwnd)
            }
            _ => None,
        }
    }
}

impl Work {
    /// A press on a checkbox claims this gesture exclusively. Never prepare
    /// an external file drag, even if the pointer leaves the checkbox column.
    pub(super) fn begin_checks(&mut self, row: usize, shift: bool) {
        self.drag.reset();
        let Some(tab) = self.tab_mut().filter(|t| !t.pending) else {
            return;
        };
        if shift {
            tab.browser_mut().select(row, true, true);
        } else if let Some(range) = tab.browser_mut().start_check_range(row) {
            self.drag = Gesture::Checking {
                target: tab.target(),
                icons: tab.icons,
                row,
                range,
            };
        }
    }

    pub(super) fn extend_checks(&mut self, next: usize, cx: &mut Context<Self>) {
        if !matches!(self.drag, Gesture::Checking { row, .. } if row != next) {
            return;
        }
        let Gesture::Checking { target, icons, mut range, .. } = std::mem::take(&mut self.drag)
        else { return };
        if target.current(self)
            && let Some(tab) = self.tab_mut().filter(|t| t.icons == icons && !t.pending)
            && tab.browser_mut().extend_check_range(&mut range, next)
        {
            self.drag = Gesture::Checking {
                target: tab.target(),
                icons,
                row: next,
                range,
            };
            cx.notify();
        }
    }

    pub(super) fn undo_checks(&mut self) -> bool {
        if !matches!(self.drag, Gesture::Checking { .. }) {
            return false;
        }
        if let Gesture::Checking { target, range, .. } = std::mem::take(&mut self.drag)
            && target.current(self)
            && let Some(tab) = self.tab_mut()
        {
            tab.browser_mut().cancel_check_range(range);
            return true;
        }
        false
    }

    pub(super) fn begin_gesture(
        &mut self,
        i: usize,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag.active() || self.form.is_some() {
            return;
        }
        self.pending.chosen();
        self.focus_list(w, cx);
        let previous = std::mem::take(&mut self.drag);
        let Some(tab) = self.tab_mut().filter(|t| !t.pending) else {
            return;
        };
        let ctrl = e.modifiers.control;
        let shift = e.modifiers.shift;
        if i >= tab.browser().len() {
            return;
        }
        let double = !ctrl && !shift && e.click_count == 2 && previous.repeats(tab.target(), i);
        let b = tab.browser_mut();
        let defer_click = !double && !ctrl && !shift && b.selected(i) && b.selection_len() > 1;
        if defer_click {
            b.context_select(i);
        } else {
            b.select(i, ctrl, shift);
        }
        if double {
            self.act(Action::Enter, w, cx);
        } else if !ctrl && !shift && b.selected(i) {
            self.drag = Gesture::Pressed {
                target: tab.target(),
                pos: e.position,
                row: i,
                defer: defer_click,
            };
        }
        cx.notify();
    }

    pub(super) fn move_gesture(
        &mut self,
        e: &MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Gesture::Checking { target, .. } = self.drag {
            if e.pressed_button != Some(MouseButton::Left) || !target.current(self) || self.closing {
                self.drag.reset();
            }
            return;
        }
        let Gesture::Pressed { target, pos, .. } = self.drag else {
            return;
        };
        if !e.dragging() || !target.current(self) || self.closing {
            self.drag.reset();
            return;
        }
        let delta = e.position - pos;
        if f32::from(delta.x).hypot(f32::from(delta.y)) < 6. {
            return;
        }
        self.drag.reset();
        if isolated() {
            self.notify("隔离测试不向其他应用拖出文件。", cx);
            return;
        }
        let Some(t) = self.tab() else { return };
        let mut req = request("extract", &t.path);
        req.options = match t.review().and_then(|options| {
            t.browser().check_paths()?;
            if t.browser().selection_len() == 0 {
                return Err("请先选择要拖出的文件。".into());
            }
            Ok(options)
        }) {
            Ok(options) => options,
            Err(e) => return self.notify(e, cx),
        };
        req.require_selection = true;
        req.options.overwrite = "error".into();
        t.scope_password(&mut req, "selection");
        // A process-local identifier only. Never derived from a member path.
        let id = self.id();
        let token = format!(
            "{:08x}-0000-4000-{:04x}-{:012x}",
            std::process::id(),
            id >> 48,
            id & 0xffff_ffff_ffff
        );
        self.notify("正在准备拖出文件，松开鼠标或按 Esc 取消。", cx);
        self.start(req.into(), Intent::Drag(token), w, cx);
    }

    pub(super) fn release_gesture(
        &mut self,
        e: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag.active() {
            self.cancel_gesture();
            return;
        }
        let Gesture::Pressed {
            target,
            row,
            pos,
            defer,
        } = std::mem::take(&mut self.drag)
        else {
            return;
        };
        let delta = e.position - pos;
        if !target.current(self) || f32::from(delta.x).hypot(f32::from(delta.y)) >= 6. {
            return;
        }
        let Some(tab) = self
            .tab_mut()
            .filter(|t| !t.pending && t.browser().selected(row))
        else {
            return;
        };
        if defer {
            tab.browser_mut().select(row, false, false);
            cx.notify();
        }
        self.drag = Gesture::Clicked {
            target: tab.target(),
            row,
        };
    }

    pub(super) fn cancel_gesture(&mut self) {
        if let Gesture::Extracting {
            job,
            token,
            cancelled,
            ..
        } = &mut self.drag
        {
            if *cancelled {
                return;
            }
            *cancelled = true;
            let id = *job;
            desktop::drag::cancel_drag_preparation(token.clone());
            if let Some(job) = self.job(id) {
                let _ = job.cancel();
            }
        }
    }
}

pub(super) fn handoff(
    token: &str,
    hwnd: Option<isize>,
    result: Result<Output, Box<Failure>>,
) -> Result<Output, Box<Failure>> {
    let cancelled = || {
        Box::new(Failure {
            cancelled: true,
            ..Failure::from("已取消拖放。".to_owned())
        })
    };
    let Some(hwnd) = hwnd else {
        return Err(cancelled());
    };
    result?;
    // GPUI captures the mouse during a press. Only release our own capture.
    unsafe {
        if hwnd != 0 && GetCapture().0 as isize == hwnd {
            let _ = ReleaseCapture();
        }
    }
    match desktop::drag::finish_drag(token.to_owned()) {
        Ok(true) => Ok(Output::Receipt(serde_json::json!({"drag_copied":true}))),
        Ok(false) => Err(cancelled()),
        Err(e) => Err(Box::new(Failure::from(e))),
    }
}

#[cfg(test)]
mod tests {
    use super::{Gesture, dispatch::Control};

    #[test]
    fn cancelling_a_finished_worker_before_ui_delivery_blocks_ole() {
        let mut gesture = Gesture::default();
        let control = Control::default();
        gesture.prepare(4, "pending".into(), 9);
        // The worker has detached. The UI still exposes the running row
        // until its queued Finished event has been consumed.
        control.cancel().unwrap();
        assert!(control.cancelling());
        assert_eq!(gesture.handoff(4, Some(&control)), None);
    }

    #[test]
    fn stale_or_cancelled_copy_cannot_enter_the_shell() {
        let mut gesture = Gesture::default();
        let control = Control::default();
        gesture.prepare(2, "a".into(), 7);
        assert_eq!(gesture.handoff(1, Some(&control)), None);
        assert_eq!(gesture.handoff(2, None), None);
        assert!(gesture.active());
        if let Gesture::Extracting { cancelled, .. } = &mut gesture {
            *cancelled = true
        }
        assert_eq!(gesture.handoff(2, Some(&control)), None);
        gesture.reset();
        gesture.prepare(3, "b".into(), 9);
        assert_eq!(gesture.handoff(3, Some(&control)), Some(9));
        assert_eq!(gesture.handoff(3, Some(&control)), None);
    }
}
