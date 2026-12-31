"""Verify an isolated, disabled, nonactivating native window. Never capture pixels."""
from __future__ import annotations

import ctypes as c
from ctypes import wintypes as w
import re
import threading
import time

import win32con
import win32gui
import win32process

from benchmark import MARKER
from host import require, user
from native_access import Access

PASSIVE_ENV = {"QING_ZIP_BENCH_NOACTIVATE": "1"}
EXPECTED_STYLE = 0x08000080  # WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW


class GuiThread(c.Structure):
    _fields_ = [("size", w.DWORD), ("flags", w.DWORD)] + [(field, w.HWND) for field in (
        "active", "focus", "capture", "menu", "move", "caret")] + [("rect", w.RECT)]


user.GetGUIThreadInfo.argtypes = [w.DWORD, c.POINTER(GuiThread)]
user.GetGUIThreadInfo.restype = w.BOOL
user.SetThreadDesktop.argtypes = [w.HANDLE]
user.SetThreadDesktop.restype = w.BOOL


def owned_thread_info(tid, private_desktop):
    info = GuiThread()
    info.size = c.sizeof(info)
    result = []

    def query():
        # A new helper thread can join the private, non-interactive desktop
        # without changing which desktop receives input. It exits immediately.
        try:
            if private_desktop is not None and not user.SetThreadDesktop(int(private_desktop)):
                raise c.WinError(c.get_last_error())
            if not user.GetGUIThreadInfo(tid, c.byref(info)):
                raise c.WinError(c.get_last_error())
            result.append(None)
        except BaseException as error:
            result.append(error)

    if private_desktop is not None:
        thread = threading.Thread(target=query)
        thread.start()
        thread.join()
    else:
        query()
    require(len(result) == 1, "No usable GUI thread response")
    if result[0] is not None:
        raise result[0]
    return info


def status(app, hwnd):
    tid, pid = win32process.GetWindowThreadProcessId(hwnd)
    require(tid and pid == app.pid and pid in app.pids(), "Foreign window or exited Job")
    styles = win32gui.GetWindowLong(hwnd, win32con.GWL_EXSTYLE) & 0xffffffff
    info = owned_thread_info(tid, app.desktop)
    return dict(extended_style=hex(styles), disabled=not win32gui.IsWindowEnabled(hwnd),
                noactivate=(styles & EXPECTED_STYLE) == EXPECTED_STYLE,
                not_topmost=not bool(styles & win32con.WS_EX_TOPMOST),
                inactive=not info.active and not info.focus and not info.capture,
                visible=bool(win32gui.IsWindowVisible(hwnd)) and not win32gui.IsIconic(hwnd))


def check_window(app, hwnd):
    state = status(app, hwnd)
    require(all(state.values()), f"Unsafe window state: {state}")
    return state


def first_row(access):
    rows = [item.name for item in access.snapshot() if item.role == Access.ENTRY]
    require(rows and all(n == MARKER or re.fullmatch(r"B\d{6}-项目记录\.txt", n) for n in rows),
            "Visible entries do not match the ordinary archive")
    return 0 if rows[0] == MARKER else int(rows[0][1:7])


def initial(app, hwnd):
    access = Access(app, hwnd)
    access.find(MARKER, Access.ENTRY, timeout=5)
    require(first_row(access) == 0, "Fixture did not open at its start")
    return access


def scrolled(access):
    until = time.monotonic() + 1
    while time.monotonic() < until:
        index = first_row(access)
        if index:
            return index
        time.sleep(.03)
    raise RuntimeError("PostMessage wheel did not advance the visible rows")
