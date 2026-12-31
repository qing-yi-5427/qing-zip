"""Check demand-driven GPUI redraws on a private Windows desktop.

Only messages addressed to our own, still-live HWND. The second WM_SIZE is a
deliberately repeated notification, not a second minimize gesture. No global
keyboard, clipboard, real desktop switching or physical monitor changes.
"""
from contextlib import contextmanager
import time

import win32con as wc
import win32gui
import win32process

from browser import entries, hashes, only, zip_file
from host import display_modes
from preview import close, has
from workbench import Access, ROOT, launch, main, require, same_archive, until
from workbench_focus_windows import characters, expect_focus
from workbench_monitors import DETAIL, FIRST, SEARCH, SECOND, SOURCE, move
from workbench_window_restore import change


@contextmanager
def listing(exe, root, out, result):
    require(root.resolve(strict=True).is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()) and exe.is_relative_to(ROOT)
            and b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Use an isolated portable build")
    members = {FIRST: DETAIL.encode(), SECOND: b"second document"}
    sample = zip_file(root, SOURCE, members)
    before = hashes([sample])
    displays = display_modes()
    primary = next(d for d in displays if d["Flags"] & 1)
    result.update(positions=[], source=before)
    with launch(exe, [sample], root / "profile", out, result) as w:
        require(w.record["desktop"].startswith("QzBench"), "Unexpected window")
        only(w, FIRST, SECOND)
        move(w, primary, 1650, 1200, result, "initial")
        yield w, w.app.info(w.hwnd)
    require(display_modes() == displays and hashes([sample]) == before, "Unexpected change")
    same_archive(sample, members)
    result.update(source_unchanged=True)


def idle(w, label):
    w.app.check(w.hwnd)
    start = time.monotonic()
    time.sleep(1.35)  # let the one-second presentation burst expire
    w.app.check(w.hwnd)
    w.record.setdefault("idle", {})[label] = round(time.monotonic() - start, 3)


def from_iconic(w, command, *, duplicate=False):
    require(command in (wc.SC_RESTORE, wc.SC_MAXIMIZE), "Unexpected command")
    w.app.check(w.hwnd)
    owner = win32process.GetWindowThreadProcessId(w.hwnd)
    require(owner[1] == w.app.pid, "Unexpected window owner")
    win32gui.PostMessage(w.hwnd, wc.WM_SYSCOMMAND, wc.SC_MINIMIZE, 0)
    until(lambda: win32gui.IsIconic(w.hwnd), "Window did not minimize")
    time.sleep(.3)

    # A minimized window may fall below the area threshold in app.windows().
    def check():
        require(w.app.alive() and win32gui.IsIconic(w.hwnd)
                and win32process.GetWindowThreadProcessId(w.hwnd) == owner,
                "Unexpected owner or state of minimized window")

    if duplicate:
        check()
        win32gui.PostMessage(w.hwnd, wc.WM_SIZE, wc.SIZE_MINIMIZED, 0)
        w.record["actions"].append(["WM_SIZE", "SIZE_MINIMIZED"])
    check()
    win32gui.PostMessage(w.hwnd, wc.WM_SYSCOMMAND, command, 0)
    w.record["actions"].append(["from_minimized", command])
    state = wc.SW_SHOWMAXIMIZED if command == wc.SC_MAXIMIZE else wc.SW_SHOWNORMAL
    until(lambda: not win32gui.IsIconic(w.hwnd)
          and win32gui.GetWindowPlacement(w.hwnd)[1] == state, "Window placement not restored")
    w.app.check(w.hwnd)
    return w.app.info(w.hwnd)


def maximize(exe, root, out, result):
    with listing(exe, root, out, result) as (w, standard):
        reference = change(w, wc.SC_MAXIMIZE, True, standard)
        idle(w, "maximized")
        rows = entries(w)
        only(w, FIRST, SECOND)
        before = w.shot("01-maximized")
        change(w, wc.SC_RESTORE, False, standard)
        idle(w, "normal")
        w.shot("02-normal")
        after = from_iconic(w, wc.SC_MAXIMIZE)
        idle(w, "after-maximize")
        observed = w.shot("03-from-minimized")
        result.update(reference=reference, observed=after, expected_rows=rows,
                      observed_rows=entries(w), same_bitmap=before["sha256"] == observed["sha256"])
        require(after == reference and rows == result["observed_rows"], "Layout changed")
        require(result["same_bitmap"], "Direct maximize from iconic state rendered different pixels")


def duplicate(exe, root, out, result):
    with listing(exe, root, out, result) as (w, standard):
        idle(w, "before-minimize")
        w.shot("01-normal")
        restored = from_iconic(w, wc.SC_RESTORE, duplicate=True)
        require(restored == standard, "Unexpected restored bounds")
        idle(w, "before-search")
        w.button(SEARCH, Access.EDIT)
        characters(w, SEARCH, "杭州")
        only(w, FIRST)
        expect_focus(w, SEARCH)
        w.shot("02-after-search")
        result.update(duplicate_notification=True, filtered=entries(w))


def keyboard(exe, root, out, result):
    with listing(exe, root, out, result) as (w, _):
        w.button(SEARCH, Access.EDIT)
        idle(w, "before-text")
        characters(w, SEARCH, "杭州")
        only(w, FIRST)
        expect_focus(w, SEARCH)
        w.shot("01-filtered")
        w.button(FIRST, Access.ENTRY)
        idle(w, "before-preview")
        w.key(wc.VK_SPACE)
        has(w, DETAIL)
        w.wait_for("解压此项", Access.BUTTON)
        w.shot("02-preview")
        idle(w, "before-close")
        close(w, FIRST)
        only(w, FIRST)
        w.shot("03-back")
        result.update(search_preserved=True, preview_read=True)


if __name__ == "__main__":
    raise SystemExit(main({"maximize": maximize, "duplicate": duplicate, "keyboard": keyboard}))
