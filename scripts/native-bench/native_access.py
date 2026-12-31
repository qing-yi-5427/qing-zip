"""Read only a verified native qing-zip HWND's direct UI Automation children."""
from __future__ import annotations

from dataclasses import dataclass
import time

import win32gui

from host import require


@dataclass(frozen=True)
class Item:
    name: str
    role: int
    rect: tuple[int, int, int, int]
    focus: bool
    enabled: bool | None = None


class Access:
    BUTTON, EDIT, ENTRY, MENU, STATUS, TAB = 50000, 50004, 50007, 50011, 50017, 50019

    def __init__(self, app, hwnd):
        from comtypes import client

        app.check(hwnd)
        self.app, self.hwnd = app, hwnd
        # Keep generated typelib wrappers in this interpreter only.
        saved, client.gen_dir = client.gen_dir, None
        try:
            api = client.GetModule("UIAutomationCore.dll")
        finally:
            client.gen_dir = saved
        self.api = api
        self.client = client.CreateObject(api.CUIAutomation, interface=api.IUIAutomation)
        self.root = self.client.ElementFromHandle(hwnd)
        require(self.root.CurrentProcessId == app.pid, "UIA root differs from the launched process")
        self.query = self.client.CreateCacheRequest()
        self.filter = self.client.CreateTrueCondition()
        for prop in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId,
                     api.UIA_ControlTypePropertyId, api.UIA_BoundingRectanglePropertyId,
                     api.UIA_HasKeyboardFocusPropertyId):
            self.query.AddProperty(prop)
        self.scale = app.info(hwnd)["dpi"] / 96
        self._enablement = False

    def request_enablement(self):
        # Keep baseline timing reads identical unless a test needs this state.
        if not self._enablement:
            self.query.AddProperty(self.api.UIA_IsEnabledPropertyId)
            self._enablement = True

    def snapshot(self):
        return self.read_fragment(self._read)

    @staticmethod
    def read_fragment(read, *, record=None):
        """Retry a single read-only snapshot after a UIA fragment was invalidated."""
        from comtypes import COMError

        # Publishing a different view invalidates a previous fragment between
        # FindAll and GetElement. Never retain part of a stale tree.
        deadline = time.monotonic() + 1
        while True:
            try:
                return read()
            except COMError as error:
                if error.hresult != -2147220991 or time.monotonic() >= deadline:
                    raise
                if record is not None:
                    record.setdefault("fragment_invalidations", []).append(error.hresult)
                time.sleep(.02)

    def _read(self):
        self.app.check(self.hwnd)
        result = self.root.FindAllBuildCache(self.api.TreeScope_Children, self.filter, self.query)
        origin_x, origin_y = win32gui.ClientToScreen(self.hwnd, (0, 0))
        items = []
        for i in range(result.Length):
            item = result.GetElement(i)
            if item.CachedProcessId != self.app.pid or not item.CachedName:
                continue
            bounds = item.CachedBoundingRectangle
            rect = (bounds.left - origin_x, bounds.top - origin_y,
                    bounds.right - origin_x, bounds.bottom - origin_y)
            items.append(Item(item.CachedName, item.CachedControlType, rect,
                              bool(item.CachedHasKeyboardFocus),
                              bool(item.CachedIsEnabled) if self._enablement else None))
        return items

    def find(self, label, role=None, timeout=8):
        stop = time.monotonic() + timeout
        while True:
            items = self.snapshot()
            matches = [i for i in items if i.name == label and (role is None or i.role == role)]
            require(len(matches) <= 1, f"Ambiguous UIA element {label}")
            if matches:
                return matches[0]
            if time.monotonic() >= stop:
                raise TimeoutError(f"Missing UIA control {label}. Observed {[i.name for i in items[:32]]}")
            time.sleep(.015)

    def point(self, label, role=None):
        entry = self.find(label, role)
        _, _, width, height = win32gui.GetClientRect(self.hwnd)
        l, t, r, b = entry.rect
        require(0 <= l < r <= width and 0 <= t < b <= height, f"Clipped UIA target {label}")
        return [(l+r)/2/self.scale, (t+b)/2/self.scale]
