"""Optional two-monitor workbench check. No foreground desktop or settings changes.

Move only our private window with NOACTIVATE. Record actual target display,
window geometry, UIA controls, focused input and child coordinates. Committed
Chinese text uses posted WM_CHAR. This does not simulate an IME or presentation.
"""
import time

import win32con as wc
import win32gui

from browser import hashes, only, zip_file
from host import display_modes
from inputs import WindowInput
from preview import close, has
from workbench import Access, ROOT, launch, main, require, same_archive, until
from workbench_focus_windows import characters, expect_focus

SEARCH = "搜索名称或路径"
SOURCE = "旅行清单.zip"
FIRST = "春日-杭州.txt"
SECOND = "春日-苏州.txt"
DETAIL = "杭州 - 断桥与北山街"


def place_normal(w, primary, result):
    # Leave room for the frame and a visibly different maximized window
    # even on the small display of a hosted Windows worker.
    a, b, c, d = primary["Work"]
    info = w.app.info(w.hwnd)
    x, y, right, bottom = info["rect"]
    _, _, cw, ch = info["client"]
    width = min(1650, c - a - 60 - (right - x - cw))
    height = min(1200, d - b - 140 - (bottom - y - ch))
    move(w, primary, width, height, result, "initial")


def move(w, target, width, height, result, label):
    hwnd = w.hwnd
    w.app.check(hwnd)
    a, b, c, d = target["Work"]
    before = w.app.info(hwnd)
    x, y, x2, y2 = before["rect"]
    _, _, cw, ch = before["client"]
    outer_w, outer_h = width + x2 - x - cw, height + y2 - y - ch
    require(c - a >= outer_w + 60 and d - b >= outer_h + 140, "Insufficient target bounds")
    left, top = a + (c - a - outer_w)//2, b + 105
    win32gui.SetWindowPos(hwnd, 0, left, top, outer_w, outer_h,
                          wc.SWP_NOACTIVATE | wc.SWP_NOZORDER | wc.SWP_NOOWNERZORDER)
    until(lambda: w.app.info(hwnd)["monitor"] == target["Device"], "Window did not move")
    time.sleep(.24)
    w.input, w.ax = WindowInput(w.app, hwnd), Access(w.app, hwnd)
    now = w.app.info(hwnd)
    x, y, r, bottom = now["rect"]
    require(a <= x < r <= c and b <= y < bottom <= d and target["hz"] == now["hz"],
            "Test window not fully on target display")
    if now["dpi"] == before["dpi"]:
        require(now["client"][2:] == (width, height), "Unexpected physical client bounds")
    result["positions"].append(dict(stage=label, window=now))


def roundtrip(exe, root, out, result):
    require(root.resolve(strict=True).is_relative_to((ROOT / "evidence").resolve()) and
            not any(root.iterdir()) and exe.is_relative_to(ROOT) and
            b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Use a trusted private native fixture")
    displays = display_modes()
    primary = next(d for d in displays if d["Flags"] & 1)
    secondary = next((d for d in displays if not d["Flags"] & 1), None)
    require(secondary is not None, "A second monitor is required")
    contents = {FIRST: DETAIL.encode(), SECOND: b"other document"}
    sample = zip_file(root, SOURCE, contents)
    initial = hashes([sample])
    profile = root / "profile"
    result.update(displays=displays, positions=[], originals=initial)
    with launch(exe, [sample], profile, out, result) as w:
        require(w.app.profile == profile and w.record["desktop"].startswith("QzBench"),
                "Not a private launch")
        only(w, FIRST, SECOND)
        move(w, primary, 1650, 1200, result, "primary")
        w.button(SEARCH, Access.EDIT)
        characters(w, SEARCH, "春日")
        only(w, FIRST, SECOND)
        expect_focus(w, SEARCH)
        w.shot("01-landscape")
        move(w, secondary, 1650, 1200, result, "secondary")
        expect_focus(w, SEARCH)
        characters(w, SEARCH, "-杭州")
        only(w, FIRST)
        expect_focus(w, SEARCH)
        w.shot("02-filter")
        w.button(FIRST, Access.ENTRY)
        w.key(wc.VK_SPACE)
        has(w, DETAIL)
        w.wait_for("解压此项", Access.BUTTON)
        w.shot("03-preview")
        move(w, primary, 1380, 990, result, "return_with_sheet")
        has(w, DETAIL)
        w.ax.point("解压此项", Access.BUTTON)
        w.shot("04-dialog")
        close(w, FIRST)
        only(w, FIRST)
        w.button(FIRST, Access.ENTRY)
        w.button("选中项的更多操作", Access.BUTTON)
        w.button("属性", Access.MENU)
        w.wait_for("包内路径  " + FIRST)
        w.wait_for(f"已知大小  {len(contents[FIRST])} 字节")
        w.shot("05-properties")
        w.key(wc.VK_ESCAPE)
        only(w, FIRST)
    require(display_modes() == displays, "Display settings changed during observation")
    require(hashes([sample]) == initial and set(root.iterdir()) == {sample, profile},
            "Unexpected output, replacement or changed ZIP")
    same_archive(sample, contents)
    result.update(returned=True, committed_text=True, source_unchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({"roundtrip": roundtrip}))
