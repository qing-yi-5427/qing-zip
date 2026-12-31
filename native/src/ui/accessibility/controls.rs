//! Keep GPUI and UI Automation on the same focus identity. A control lives
//! only while rendered in its window. Archive and tree rows use their own
//! virtual cursor and never allocate a handle per logical entry.
use super::*;

#[derive(Default)]
pub(super) struct Controls {
    handles: HashMap<(u64, ElementId, usize), Slot>,
    previous: Option<WeakFocusHandle>,
    viewport: Option<Size<Pixels>>,
    body: Option<ScrollHandle>,
}

struct Slot {
    focus: FocusHandle,
    used: bool,
}

/// Captured by a child sheet. The parent's buttons aren't rendered while
/// covered, so retaining a handle alone would lose its element identity.
#[derive(Clone)]
pub struct SavedFocus {
    scope: u64,
    control: Option<(ElementId, usize)>,
    focus: FocusHandle,
}

impl Controls {
    pub(super) fn finish(&mut self) {
        self.handles
            .retain(|_, slot| std::mem::take(&mut slot.used));
    }

    pub(super) fn reveal(&self, control: Option<&FocusHandle>) -> Option<ScrollHandle> {
        let body = self.body.as_ref()?;
        if let Some(handle) = control
            && self.previous.as_ref()? != handle
        {
            return None;
        }
        Some(body.clone())
    }

    fn acquire(&mut self, scope: u64, id: ElementId, cx: &App) -> FocusHandle {
        // Identical commands in more than one toolbar need separate stops.
        let mut key = (scope, id, 0);
        while self.handles.get(&key).is_some_and(|slot| slot.used) {
            key.2 += 1;
        }
        let slot = self.handles.entry(key).or_insert_with(|| Slot {
            focus: cx.focus_handle().tab_stop(true),
            used: false,
        });
        slot.used = true;
        slot.focus.clone()
    }
}

impl<T: Clone + std::fmt::Debug + 'static> Accessibility<T> {
    pub fn save_focus(&self, w: &Window, cx: &App) -> Option<Box<SavedFocus>> {
        let focus = w.focused(cx)?;
        let frame = self.frame.borrow();
        let scope = frame.scope;
        let control = frame
            .controls
            .handles
            .iter()
            .find_map(|((s, id, n), slot)| {
                (*s == scope && slot.focus.is_focused(w)).then(|| (id.clone(), *n))
            });
        Some(Box::new(SavedFocus {
            scope,
            control,
            focus,
        }))
    }

    pub fn restore_focus(&self, scope: u64, saved: &SavedFocus, w: &mut Window) {
        if saved.scope != scope {
            return;
        }
        if let Some((id, n)) = &saved.control {
            self.frame.borrow_mut().controls.handles.insert(
                (scope, id.clone(), *n),
                Slot {
                    focus: saved.focus.clone(),
                    used: false,
                },
            );
        }
        w.focus(&saved.focus);
    }

    pub fn save_focus_or(&self, w: &Window, cx: &App, root: &FocusHandle) -> Box<SavedFocus> {
        self.save_focus(w, cx).unwrap_or_else(|| {
            Box::new(SavedFocus {
                scope: self.current_scope(),
                control: None,
                focus: root.clone(),
            })
        })
    }

    /// A resize can hide a focused control behind a fixed footer. Follow it
    /// once per viewport change, leaving wheel scrolling and redraws alone.
    pub fn form_body<E>(
        &self,
        scroll: &ScrollHandle,
        focus: Option<FocusHandle>,
        viewport: Size<Pixels>,
        build: impl FnOnce() -> E,
    ) -> E {
        {
            let mut frame = self.frame.borrow_mut();
            let controls = &mut frame.controls;
            let focus = focus.as_ref().map(FocusHandle::downgrade);
            if controls.previous != focus || controls.viewport != Some(viewport) {
                controls.viewport = Some(viewport);
                controls.previous = focus;
                controls.body = Some(scroll.clone());
            }
        }
        let body = build();
        // The heading and footer sit outside the scrollable body.
        self.frame.borrow_mut().controls.body = None;
        body
    }

    /// Reveal the whole invalid row, including a wrapping explanation. Claim
    /// the pending focus scroll before constructing the nested editor so its
    /// smaller bounds cannot cause a second adjustment in the same frame.
    pub fn reveal_group(
        &self,
        scroll: &ScrollHandle,
        requested: bool,
    ) -> Option<impl IntoElement + use<T>> {
        let focused = self.frame.borrow_mut().controls.body.take().is_some();
        if !requested && !focused {
            return None;
        }
        let scroll = scroll.clone();
        let frame = self.frame.clone();
        let scope = self.current_scope();
        Some(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, _| {
                    if scope == frame.borrow().scope {
                        reveal(&scroll, bounds, w);
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    /// Register a tab stop and its accessible node together. Disabled and
    /// covered controls must not call this method.
    pub fn control(
        &self,
        button: Stateful<Div>,
        label: String,
        command: T,
        selected: impl Into<accesskit::Toggled>,
        role: Role,
        cx: &App,
    ) -> Stateful<Div> {
        let Some(id) = Element::id(&button) else {
            return button;
        };
        let focus = {
            let mut frame = self.frame.borrow_mut();
            let scope = frame.scope;
            frame.controls.acquire(scope, id, cx)
        };
        button
            .track_focus(&focus)
            .child(self.focus_target(label, command, selected, role, focus))
    }

    /// For a composite widget that already owns a roving tab stop.
    pub fn focus_target<S: Into<accesskit::Toggled>>(
        &self,
        label: String,
        command: T,
        selected: S,
        role: Role,
        focus: FocusHandle,
    ) -> impl IntoElement + use<T, S> {
        let selected = selected.into();
        self.node(
            self.current_scope(),
            label,
            Some(command),
            selected == accesskit::Toggled::True,
            role,
            Some(Detail::Control(focus, selected)),
        )
    }
}

/// Bounds are in window coordinates after GPUI has applied the current offset.
/// Account for the focus ring and keep the first line of an oversized editor
/// visible. Clamp to the actual scroll range to avoid fractional jitter.
fn shift(view: Bounds<Pixels>, control: Bounds<Pixels>) -> Pixels {
    let gap = px(5.).min((view.size.height - control.size.height).max(px(0.)) * 0.5);
    if control.top() < view.top() + gap || control.size.height > view.size.height {
        view.top() + gap - control.top()
    } else {
        (view.bottom() - gap - control.bottom()).min(px(0.))
    }
}

pub(super) fn reveal(scroll: &ScrollHandle, bounds: Bounds<Pixels>, w: &Window) {
    let offset = scroll.offset();
    let max = scroll.max_offset().height;
    let y = (offset.y + shift(scroll.bounds(), bounds)).clamp(-max, px(0.));
    if y != offset.y {
        scroll.set_offset(point(offset.x, y));
        w.request_animation_frame();
    }
}

#[cfg(test)]
mod tests {
    use super::shift;
    use gpui::{Bounds, Pixels, point, px, size};

    fn rect(top: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(top)), size(px(100.), px(height)))
    }

    #[test]
    fn focus_scroll_preserves_visible_controls_and_reveals_both_edges() {
        let view = rect(100., 300.);
        assert_eq!(shift(view, rect(105., 50.)), px(0.));
        assert_eq!(shift(view, rect(345., 50.)), px(0.));
        assert_eq!(shift(view, rect(55., 50.)), px(50.));
        assert_eq!(shift(view, rect(351., 50.)), px(-6.));
        assert_eq!(shift(view, rect(120., 500.)), px(-20.));
        assert_eq!(shift(view, rect(100., 300.)), px(0.));
    }
}
