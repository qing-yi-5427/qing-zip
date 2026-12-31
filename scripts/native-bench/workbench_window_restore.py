"""Exercise maximize, minimize and restore on a private overlapped GPUI window.

Inspect changes to this one HWND, a typed filter and the active preview.
No desktop switching, global input, display configuration or shell settings.
"""
import time

import win32con as wc
import win32gui
import win32process

from browser import hashes, only, zip_file
from host import display_modes
from preview import close, has
from workbench import Access, ROOT, launch, main, require, same_archive, until
from workbench_focus_windows import characters, expect_focus
from workbench_monitors import DETAIL, FIRST, SEARCH, SECOND, SOURCE, move


def change(w, command, maximized, standard):
    w.app.check(w.hwnd)
    win32gui.PostMessage(w.hwnd, wc.WM_SYSCOMMAND, command, 0)
    if command == wc.SC_MINIMIZE:
        until(lambda: win32gui.IsIconic(w.hwnd), "Window did not minimize")
        time.sleep(.3)
        require(w.app.alive() and win32gui.IsIconic(w.hwnd)
                and win32process.GetWindowThreadProcessId(w.hwnd)[1] == w.app.pid,
                "Unexpected owner of the minimized window")
        win32gui.PostMessage(w.hwnd, wc.WM_SYSCOMMAND, wc.SC_RESTORE, 0)

    def settled():
        if win32gui.IsIconic(w.hwnd):
            return False
        cmd = win32gui.GetWindowPlacement(w.hwnd)[1]
        correct = cmd == (wc.SW_SHOWMAXIMIZED if maximized else wc.SW_SHOWNORMAL)
        now = w.app.info(w.hwnd)
        if maximized:
            return correct and all(now["client"][i] > standard["client"][i] for i in (2, 3))
        return correct and now["rect"] == standard["rect"] and now["client"] == standard["client"]

    until(settled, "Initial work area or maximized bounds were not restored")
    w.app.check(w.hwnd)
    current = w.app.info(w.hwnd)
    require(all(current[k] == standard[k] for k in ("window_class", "dpi", "monitor", "hz")),
            "Unexpected change of display on restore")
    return current


def placement(exe, root, out, result):
    require(root.is_relative_to(ROOT / "evidence") and not any(root.iterdir())
            and exe.is_relative_to(ROOT) and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Use an isolated local workbench")
    contents = {FIRST: DETAIL.encode(), SECOND: b"another document"}
    sample = zip_file(root, SOURCE, contents)
    original = hashes([sample])
    displays = display_modes()
    primary = next(d for d in displays if d["Flags"] & 1)
    result.update(positions=[])
    with launch(exe, [sample], root / "profile", out, result) as w:
        require(w.record["desktop"].startswith("QzBench"), "Not a test window")
        only(w, FIRST, SECOND)
        move(w, primary, 1650, 1200, result, "initial")
        standard = w.app.info(w.hwnd)
        w.button(SEARCH, Access.EDIT)
        characters(w, SEARCH, "杭州")
        only(w, FIRST)
        w.shot("01-initial")
        for cmd, label in ((wc.SC_MAXIMIZE, "02-maximized"),
                           (wc.SC_RESTORE, "03-restored"),
                           (wc.SC_MINIMIZE, "04-after-minimize")):
            info = change(w, cmd, cmd == wc.SC_MAXIMIZE, standard)
            result["positions"].append(dict(stage=label, window=info))
            only(w, FIRST)
            expect_focus(w, SEARCH)
            w.shot(label)
        w.button(FIRST, Access.ENTRY)
        w.key(wc.VK_SPACE)
        has(w, DETAIL)
        for cmd, label in ((wc.SC_MAXIMIZE, "05-preview-full"),
                           (wc.SC_RESTORE, "06-preview-restored")):
            info = change(w, cmd, cmd == wc.SC_MAXIMIZE, standard)
            result["positions"].append(dict(stage=label, window=info))
            has(w, DETAIL)
            w.ax.point("解压此项", Access.BUTTON)
            w.shot(label)
        close(w, FIRST)
        only(w, FIRST)
    require(hashes([sample]) == original and display_modes() == displays, "Unexpected change")
    same_archive(sample, contents)
    result.update(source_unchanged=True, filter_preserved=True, preview_preserved=True)


if __name__ == "__main__":
    raise SystemExit(main({"placement": placement}))
