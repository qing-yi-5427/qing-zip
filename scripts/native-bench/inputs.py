"""Post local messages only to a verified private qing-zip window."""
from __future__ import annotations

import time

import win32api
import win32con as wc
import win32gui
import win32process

from host import require


class WindowInput:
    def __init__(self, app, hwnd, *, webview=False):
        self.app = app
        self.hwnd = hwnd
        self.target = hwnd
        self.scale = app.info(hwnd)["dpi"] / 96
        if webview:
            renderers = []

            def collect(child, _):
                if (win32gui.GetClassName(child) == "Chrome_RenderWidgetHostHWND"
                        and win32gui.IsWindowVisible(child)
                        and win32process.GetWindowThreadProcessId(child)[1] in app.pids()):
                    renderers.append(child)
                return True

            win32gui.EnumChildWindows(hwnd, collect, None)
            require(len(renderers) == 1, "Expected one owned WebView renderer")
            self.target = renderers[0]

    def _verify(self):
        self.app.check(self.hwnd)
        if self.target != self.hwnd:
            require(win32gui.IsChild(self.hwnd, self.target) and
                    win32process.GetWindowThreadProcessId(self.target)[1] in self.app.pids(),
                    "Input target is outside the owned window tree")

    def click(self, x, y):
        """Client coordinates in logical pixels. Return the pre-dispatch time."""
        self._verify()
        x, y = round(x * self.scale), round(y * self.scale)
        _, _, width, height = win32gui.GetClientRect(self.target)
        require(0 <= x < width and 0 <= y < height, "Point outside client area")
        point = win32api.MAKELONG(x, y)
        start = time.perf_counter()
        win32gui.PostMessage(self.target, wc.WM_MOUSEMOVE, 0, point)
        win32gui.PostMessage(self.target, wc.WM_LBUTTONDOWN, wc.MK_LBUTTON, point)
        win32gui.PostMessage(self.target, wc.WM_LBUTTONUP, 0, point)
        return start

    def key(self, key):
        self._verify()
        lparam = 1 | (win32api.MapVirtualKey(key, 0) << 16)
        start = time.perf_counter()
        win32gui.PostMessage(self.target, wc.WM_KEYDOWN, key, lparam)
        win32gui.PostMessage(self.target, wc.WM_KEYUP, key, lparam | 0xc0000000)
        return start

    def text(self, value):
        self._verify()
        require(value.isascii() and value.isprintable(), "Only simple search input is supported")
        start = time.perf_counter()
        for char in value:
            win32gui.PostMessage(self.target, wc.WM_CHAR, ord(char), 1)
        return start

    def resize(self, width, height):
        """Set physical client pixels without moving, activating or changing Z-order."""
        self._verify()
        x, y, right, bottom = win32gui.GetWindowRect(self.hwnd)
        _, _, current_w, current_h = win32gui.GetClientRect(self.hwnd)
        start = time.perf_counter()
        win32gui.SetWindowPos(self.hwnd, 0, 0, 0,
                              width + right - x - current_w, height + bottom - y - current_h,
                              wc.SWP_NOACTIVATE | wc.SWP_NOMOVE | wc.SWP_NOZORDER)
        return start
