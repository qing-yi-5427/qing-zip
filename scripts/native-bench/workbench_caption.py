"""Exercise caption hit tests and button transitions on an owned hidden desktop.

Only the app's verified HWND receives messages. Never move the real cursor, switch
the input desktop, issue a system command or position a window as a test action.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import tempfile
import time
import zipfile

import win32api
import win32con as wc
import win32gui as win
import win32process

from host import private_app, require
from inputs import WindowInput
from native_access import Access

ROOT = Path(__file__).resolve().parents[2]
EXPECTED = [wc.HTCAPTION, wc.HTCLOSE, wc.HTMAXBUTTON, wc.HTMINBUTTON]


def until(predicate, message, timeout=4):
    end = time.monotonic() + timeout
    while not predicate():
        require(time.monotonic() < end, message)
        time.sleep(.03)


def packed(point):
    x, y = point
    require(-32768 <= x <= 32767 and -32768 <= y <= 32767, "Point outside signed LPARAM")
    return win32api.MAKELONG(x & 65535, y & 65535)


class Caption:
    def __init__(self, app, hwnd, row):
        self.app, self.hwnd, self.row = app, hwnd, row
        app.check(hwnd)
        self.input = WindowInput(app, hwnd)
        self.scale = app.info(hwnd)["dpi"] / 96

    def message(self, message, hit, data):
        self.app.check(self.hwnd)
        return win.SendMessageTimeout(self.hwnd, message, hit, data,
                                      wc.SMTO_ABORTIFHUNG, 2500)[1]

    def point(self, x, y=22):
        self.app.check(self.hwnd)
        _, _, width, height = win.GetClientRect(self.hwnd)
        pt = ((width if x < 0 else 0) + round(x * self.scale), round(y * self.scale))
        require(0 <= pt[0] < width and 0 <= pt[1] < height, "Outside client")
        return packed(pt), packed(win.ClientToScreen(self.hwnd, pt))

    def hit(self, x, y=22):
        return self.message(wc.WM_NCHITTEST, 0, self.point(x, y)[1])

    def gesture(self, x, expected, *, release=None, double=False, cancel=False):
        client, screen = self.point(x)
        before = self.hit(x)
        self.message(wc.WM_MOUSEMOVE, 0, client)
        pressed = self.hit(x)
        self.message(wc.WM_NCMOUSEMOVE, pressed, screen)
        before_rect = win.GetWindowRect(self.hwnd)
        require(pressed == expected, f"Unexpected down hit {pressed} for {x}")
        event = dict(x=x, before_hit=before, down=pressed, before=before_rect,
                     double=double, cancel=cancel)
        self.row.setdefault("gestures", []).append(event)
        msg = wc.WM_NCLBUTTONDBLCLK if double else wc.WM_NCLBUTTONDOWN
        self.message(msg, pressed, screen)
        if double:
            return
        if cancel:
            self.message(wc.WM_CANCELMODE, 0, 0)
        if release is not None:
            _, screen = self.point(release)
        up = self.message(wc.WM_NCHITTEST, 0, screen)
        event["up"] = up
        self.message(wc.WM_NCLBUTTONUP, up, screen)

    def placement(self):
        self.app.check(self.hwnd)
        return win.GetWindowPlacement(self.hwnd)[1], win.GetWindowRect(self.hwnd)

    def geometry(self):
        initial = self.app.info(self.hwnd)
        self.row["initial"] = initial
        positions = [61, -23, -69, -115]
        self.row["without_move"] = [self.hit(x) for x in positions]
        self.message(wc.WM_MOUSEMOVE, 0, self.point(-23)[0])
        self.row["after_close_hover"] = [self.hit(x) for x in positions]
        self.row["client"] = self.hit(61, 68)
        self.row["top_border"] = self.hit(61, 1)
        self.gesture(-69, wc.HTMAXBUTTON)
        time.sleep(.4)
        state, rect = self.placement()
        self.row["max"] = dict(state=state, rect=rect)
        require(self.row["without_move"] == EXPECTED and self.row["after_close_hover"] == EXPECTED,
                "Caption hit relies on stale cursor data")
        require(self.row["client"] == wc.HTCLIENT and self.row["top_border"] == wc.HTTOP,
                "Content or resize edge intercepted")
        require(state == wc.SW_SHOWMAXIMIZED and rect != initial["rect"],
                "Non-client press and release did not maximize the window")
        self.gesture(-69, wc.HTMAXBUTTON)
        until(lambda: self.placement() == (wc.SW_SHOWNORMAL, initial["rect"]),
              "Restore failed to recover the original rectangle")
        self.row["restored"] = win.GetWindowRect(self.hwnd)
        self.gesture(-69, wc.HTMAXBUTTON, release=-23)
        self.gesture(-23, wc.HTCLOSE, cancel=True)
        time.sleep(.15)
        require(self.placement() == (wc.SW_SHOWNORMAL, initial["rect"]),
                "A cancelled or mismatched release activated a caption button")
        self.gesture(61, wc.HTCAPTION, double=True)
        until(lambda: self.placement()[0] == wc.SW_SHOWMAXIMIZED, "Caption double-click failed")
        self.row["double_max"] = win.GetWindowRect(self.hwnd)
        self.gesture(61, wc.HTCAPTION, double=True)
        until(lambda: self.placement() == (wc.SW_SHOWNORMAL, initial["rect"]),
              "Caption double-click did not restore")
        self.row["double_restore"] = win.GetWindowRect(self.hwnd)

    def drag(self):
        # DefWindowProc owns the move loop. Posted messages do not change the
        # physical cursor or button state on a non-input desktop. Report the
        # observed rectangle separately; never claim a physical drag from it.
        begin, start = self.point(61)
        self.message(wc.WM_MOUSEMOVE, 0, begin)
        hit = self.hit(61)
        require(hit == wc.HTCAPTION, "No caption drag target")
        before = self.placement()[1]
        finish, end = self.point(98, 34)
        for msg, key, pt in [
            (wc.WM_NCLBUTTONDOWN, hit, start),
            (wc.WM_MOUSEMOVE, wc.MK_LBUTTON, finish),
            (wc.WM_LBUTTONUP, 0, finish),
            (wc.WM_NCLBUTTONUP, hit, end),
        ]:
            self.app.check(self.hwnd)
            win.PostMessage(self.hwnd, msg, key, pt)
            time.sleep(.055)
        after = self.placement()[1]
        self.row["posted_drag"] = dict(before=before, after=after, hit=hit,
                                       moved=before[:2] != after[:2], physical_drag_tested=False)

    def menu(self):
        ax = Access(self.app, self.hwnd)
        logical = ax.point("主菜单", Access.BUTTON)
        require(self.hit(*logical) == wc.HTCLIENT, "Caption covered the main menu")
        self.input.click(*logical)
        ax.find("使用说明", Access.MENU)
        self.input.key(wc.VK_ESCAPE)
        time.sleep(.18)
        self.row["menu_client"] = logical
        self.input.key(wc.VK_F1)
        ax.find("项目主页", Access.BUTTON)
        self.modal(ax, "项目主页", Access.BUTTON)
        self.input.key(wc.VK_ESCAPE)
        ax.find("主菜单", Access.BUTTON)

    def modal(self, ax, label, role):
        self.row["modal"] = [self.hit(x) for x in [61, -23, -69, -115]]
        require(self.row["modal"] == EXPECTED, "Modal covered the window controls")
        if "menu_client" in self.row:
            require(self.hit(*self.row["menu_client"]) == wc.HTCAPTION,
                    "The client's menu is live over a modal")
        original = win.GetWindowRect(self.hwnd)
        self.gesture(-69, wc.HTMAXBUTTON)
        until(lambda: self.placement()[0] == wc.SW_SHOWMAXIMIZED, "Modal blocked maximize")
        ax.find(label, role)
        self.gesture(-69, wc.HTMAXBUTTON)
        until(lambda: self.placement() == (wc.SW_SHOWNORMAL, original), "Modal blocked restore")
        ax.find(label, role)

    def files_sheet(self):
        ax = Access(self.app, self.hwnd)
        self.input.key(wc.VK_TAB)  # The other pane is the disposable archive directory.
        self.input.key(wc.VK_F7)
        ax.find("创建", Access.BUTTON, timeout=3)
        self.modal(ax, "创建", Access.BUTTON)
        self.input.key(wc.VK_ESCAPE)
        time.sleep(.2)

    def finish(self, minimize):
        if minimize:
            self.gesture(-115, wc.HTMINBUTTON)
            until(lambda: win.IsIconic(self.hwnd), "The minimize button did not minimize")
            self.row["minimized"] = win.GetWindowPlacement(self.hwnd)[1]
            # The hidden desktop has no taskbar. End the already-verified
            # minimized instance, separately from our titlebar-close trials.
            require(self.app.alive() and win32process.GetWindowThreadProcessId(self.hwnd)[1]
                    == self.app.pid, "Minimized target changed")
            win.PostMessage(self.hwnd, wc.WM_CLOSE, 0, 0)
        else:
            self.gesture(-23, wc.HTCLOSE)
        until(lambda: not win.IsWindow(self.hwnd), "Window did not close")
        self.row["closed_by"] = "cleanup" if minimize else "caption"


def trial(exe, folder, kind, minimize, row):
    with tempfile.TemporaryDirectory(dir=folder) as temp:
        root = Path(temp)
        args = []
        if kind == "compact":
            source = root / "input"
            source.mkdir()
            (source / "readme.txt").write_bytes(b"disposable")
            args = ["--compress-folder", source]
        if kind == "files":
            source = root / "files.zip"
            with zipfile.ZipFile(source, "w") as z:
                z.writestr("only.txt", "private")
            args = [source]
        with private_app(exe, args, root / "profile", row, accept_exit=True) as app:
            main = hwnd = app.hwnd()
            time.sleep(.45)
            if kind == "files":
                Access(app, main).find("only.txt", Access.ENTRY)
                WindowInput(app, main).key(wc.VK_F6)
                hwnd = app.hwnd(predicate=lambda h: h != main and "文件管理" in win.GetWindowText(h))
                time.sleep(.35)
            target = Caption(app, hwnd, row)
            if not minimize:
                target.geometry()
                target.drag()
                if kind == "main":
                    target.menu()
                if kind == "files":
                    target.files_sheet()
            target.finish(minimize)
            if kind != "files":
                until(lambda: not app.alive(), "Process remained alive after closing its last window")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--case", choices=("main", "compact", "files"), action="append")
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    folder = args.out.resolve()
    require(exe.is_relative_to(ROOT) and exe.name.lower() == "qing-zip.exe", "Unexpected executable")
    require(folder.parent == ROOT / "evidence" and folder.name.startswith("title26-"),
            "Use a fresh evidence/title26-* folder")
    folder.mkdir()
    report = dict(exe=str(exe), sha256=hashlib.sha256(exe.read_bytes()).hexdigest(), trials=[])
    for kind in args.case or ("main", "compact", "files"):
        for minimize in (False, True):
            row = dict(kind=kind, minimize=minimize)
            report["trials"].append(row)
            try:
                trial(exe, folder, kind, minimize, row)
                row["passed"] = True
            except Exception as exc:
                row.update(passed=False, error=str(exc))
            finally:
                (folder / "caption.json").write_text(json.dumps(report, indent=2, ensure_ascii=False),
                                                      encoding="utf-8")
            print(kind, "minimize" if minimize else "caption", row.get("error", "PASS")[:280], flush=True)
    print("Only posted drag messages were tested. Physical dragging needs a real input desktop.")
    return int(any(not row["passed"] for row in report["trials"]))


if __name__ == "__main__":
    raise SystemExit(main())
