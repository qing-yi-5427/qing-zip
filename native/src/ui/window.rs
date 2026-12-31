//! Display only HWNDs owned by this process. Do not synthesize keyboard input
//! to force foreground activation. Windows retains its normal focus policy.
use gpui::{App, Bounds, Pixels, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect},
    UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled},
    UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId,
        IsIconic, IsZoomed, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
        SWP_NOZORDER, SWP_SHOWWINDOW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
        ShowWindow, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    },
};

/// Opt in only in an explicitly isolated, noninteractive measurement. The
/// runner posts messages to its own HWND. A partial guard must stay hidden.
fn passive() -> bool {
    std::env::var_os("QING_ZIP_ISOLATED").as_deref() == Some(std::ffi::OsStr::new("1"))
        && std::env::var_os("QING_ZIP_BENCH_NOACTIVATE").as_deref()
            == Some(std::ffi::OsStr::new("1"))
}

pub(super) fn handle(w: &Window) -> Option<isize> {
    match HasWindowHandle::window_handle(w).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}
fn defer(w: &Window, cx: &App, action: impl FnOnce(HWND) + 'static) {
    let Some(raw) = handle(w) else { return };
    cx.foreground_executor()
        .spawn(async move {
            let hwnd = HWND(raw as _);
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
            }
            if pid == std::process::id() {
                action(hwnd);
            }
        })
        .detach();
}

pub fn present(w: &Window, bounds: Bounds<Pixels>, cx: &App) {
    place(w, bounds, None, cx)
}

/// Transition from a configuration sheet to a compact progress view. Keep a
/// manually resized, snapped, maximized or minimized window just as it is.
pub fn fit_client(w: &Window, from: (u16, u16), to: (u16, u16), cx: &App) {
    let bounds = Bounds {
        origin: Default::default(),
        size: gpui::size(gpui::px(f32::from(to.0)), gpui::px(f32::from(to.1))),
    };
    place(w, bounds, Some(from), cx)
}
fn place(w: &Window, bounds: Bounds<Pixels>, from: Option<(u16, u16)>, cx: &App) {
    let scale = w.scale_factor();
    let physical = move |n: Pixels| (f32::from(n) * scale).round() as i32;
    defer(w, cx, move |hwnd| unsafe {
        let passive = passive();
        if passive {
            let required = (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0 as isize;
            let prev = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let _ = SetWindowLongPtrW(
                hwnd,
                GWL_EXSTYLE,
                (prev & !(WS_EX_APPWINDOW.0 as isize)) | required,
            );
            let _ = EnableWindow(hwnd, false);
            if IsWindowEnabled(hwnd).as_bool()
                || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_APPWINDOW.0 as isize != 0
                || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & required != required
            {
                return;
            }
        }
        let show = if passive { SW_SHOWNOACTIVATE } else { SW_SHOW };
        let mut outer = RECT::default();
        let mut client = RECT::default();
        if GetWindowRect(hwnd, &mut outer).is_err() || GetClientRect(hwnd, &mut client).is_err() {
            if from.is_none() {
                let _ = ShowWindow(hwnd, show);
                super::observer::request(hwnd);
            }
            return;
        }
        if let Some((width, height)) = from
            && (IsIconic(hwnd).as_bool()
                || IsZoomed(hwnd).as_bool()
                || (client.right - client.left - physical(gpui::px(width as f32))).abs() > 2
                || (client.bottom - client.top - physical(gpui::px(height as f32))).abs() > 2)
        {
            return;
        }
        let width_extra = (outer.right - outer.left) - (client.right - client.left);
        let height_extra = (outer.bottom - outer.top) - (client.bottom - client.top);
        let mut width = physical(bounds.size.width) + width_extra;
        let mut height = physical(bounds.size.height) + height_extra;
        let mut x = physical(bounds.origin.x) - width_extra / 2;
        let mut y = physical(bounds.origin.y) - height_extra / 2;
        if from.is_some() {
            x = outer.left + (outer.right - outer.left - width) / 2;
            y = outer.top + (outer.bottom - outer.top - height) / 2;
        }
        let rect = RECT {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        };
        let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let area = info.rcWork;
            width = width.min(area.right - area.left);
            height = height.min(area.bottom - area.top);
            x = x.clamp(area.left, area.right - width);
            y = y.clamp(area.top, area.bottom - height);
        }
        if SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER
                | if from.is_some() {
                    SWP_NOACTIVATE
                } else if passive {
                    SWP_NOACTIVATE | SWP_SHOWWINDOW
                } else {
                    SWP_SHOWWINDOW
                },
        )
        .is_err()
            && from.is_none()
        {
            let _ = ShowWindow(hwnd, show);
        }
        if from.is_none() && !passive {
            let _ = SetForegroundWindow(hwnd);
            super::observer::request(hwnd);
        }
    })
}
pub fn restore(w: &Window, cx: &App) {
    if passive() {
        return;
    }
    defer(w, cx, |hwnd| unsafe {
        let _ = ShowWindow(
            hwnd,
            if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        let _ = SetForegroundWindow(hwnd);
    });
}
pub fn hide_window(w: &Window, cx: &App) {
    defer(w, cx, |hwnd| unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    });
}
