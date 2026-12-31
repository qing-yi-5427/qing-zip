//! Window messages run on the owning HWND thread. Do not enter GPUI in a
//! subclass procedure. The root observer and native input share one deadline.
mod repaint;

use super::contrast;
use async_channel::Sender;
use gpui::Context;
use repaint::Repaint;
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Controls::WM_MOUSELEAVE,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

struct Signals {
    settings: Sender<()>,
    repaint: Repaint,
}

thread_local! {
    static WINDOWS: RefCell<HashMap<isize, Rc<Signals>>> = RefCell::new(HashMap::new());
}

// A subclass is keyed by procedure and identifier together. No pointers
// into a Rust view or allocation are stored in the native window.
const ID: usize = 1;

fn registered(raw: isize) -> Option<Rc<Signals>> {
    WINDOWS
        .try_with(|table| table.try_borrow().ok()?.get(&raw).cloned())
        .ok()?
}

// A render can be a pre-layout for dispatch_key_event without a present.
// Consume requests only on WM_PAINT or on an ineligible window. Leave
// notifications raised inside the paint eligible to ask for another frame.
fn cancel_pending(raw: isize) {
    if let Some(signals) = registered(raw) {
        signals.repaint.cancel(HWND(raw as _));
    }
}

pub(super) fn request(hwnd: HWND) {
    if let Some(signals) = registered(hwnd.0 as isize) {
        signals.repaint.request(hwnd);
    }
}

unsafe extern "system" fn observe(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    let key = hwnd.0 as isize;
    match message {
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
            #[cfg(debug_assertions)]
            if message == WM_SYSCOLORCHANGE {
                contrast::advance_fixture();
            }
            contrast::invalidate();
            if let Some(signals) = registered(key) {
                let _ = signals.settings.try_send(());
            }
        }
        WM_NCDESTROY => {
            cancel_pending(key);
            let _ = WINDOWS.try_with(|table| {
                if let Ok(mut map) = table.try_borrow_mut() {
                    map.remove(&key);
                    if map.is_empty() {
                        contrast::invalidate();
                    }
                }
            });
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(observe), id);
            }
        }
        WM_TIMER if w.0 == repaint::ID => {
            if let Some(signals) = registered(key) {
                signals.repaint.timer(hwnd);
            }
            return LRESULT(0);
        }
        WM_PAINT => cancel_pending(key),
        WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE | WM_ENTERMENULOOP | WM_EXITMENULOOP => {
            if let Some(signals) = registered(key) {
                signals
                    .repaint
                    .modal(hwnd, matches!(message, WM_ENTERSIZEMOVE | WM_ENTERMENULOOP));
            }
        }
        WM_ENABLE | WM_SHOWWINDOW if w.0 == 0 => cancel_pending(key),
        WM_SIZE if w.0 == SIZE_MINIMIZED as usize => cancel_pending(key),
        // Child inputs or a list can redraw without notifying the root entity.
        WM_ENABLE
        | WM_SHOWWINDOW
        | WM_KEYUP
        | WM_KEYDOWN
        | WM_SYSKEYDOWN
        | WM_SYSKEYUP
        | WM_CHAR
        | WM_IME_STARTCOMPOSITION
        | WM_IME_COMPOSITION
        | WM_IME_ENDCOMPOSITION
        | WM_LBUTTONDOWN
        | WM_LBUTTONUP
        | WM_RBUTTONUP
        | WM_MOUSEWHEEL
        | WM_MOUSEHWHEEL
        | WM_MOUSELEAVE
        | WM_MOUSEMOVE => request(hwnd),
        _ => (),
    }
    unsafe { DefSubclassProc(hwnd, message, w, l) }
}

pub fn observe_system<T: 'static>(raw: isize, cx: &mut Context<T>) {
    if raw == 0 {
        return;
    }
    let hwnd = HWND(raw as _);
    if !unsafe { SetWindowSubclass(hwnd, Some(observe), ID, 0) }.as_bool() {
        contrast::uncached();
        return;
    }
    let (tx, rx) = async_channel::bounded(1);
    let signals = Rc::new(Signals {
        settings: tx,
        repaint: Repaint::default(),
    });
    let weak = Rc::downgrade(&signals);
    WINDOWS.with(|map| map.borrow_mut().insert(raw, signals));
    // Observe the entity weakly. Destroying its HWND drops the registration
    // even if the view finishes an asynchronous task later.
    cx.observe_self(move |_, _| {
        if let Some(signals) = weak.upgrade() {
            signals.repaint.request(HWND(raw as _));
        }
    })
    .detach();
    cx.spawn(async move |this, cx| {
        while rx.recv().await.is_ok() {
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        }
    })
    .detach();
}
