"""Exercise checkbox drags across virtualized rows on a private desktop."""
import win32api
import win32con as wc
import win32gui

from browser import hashes
from workbench import Access, launch, main, require, until
from workbench_focus import focus
from workbench_large_list import CHECK, build, expect, item, rows, totals, unchanged


def pointer(w, name, message):
    x, y = w.ax.point("选择 " + name, CHECK)
    x, y = round(x*w.input.scale), round(y*w.input.scale)
    _, _, width, height = win32gui.GetClientRect(w.hwnd)
    require(0 <= x < width and 0 <= y < height, "Hit outside list")
    flags = 0 if message == wc.WM_LBUTTONUP else wc.MK_LBUTTON
    w.app.check(w.hwnd)
    win32gui.PostMessage(w.hwnd, message, flags, win32api.MAKELONG(x, y))
    w.record["actions"].append(["checkbox", name, message, x, y])


def scroll_range(exe, root, out, result):
    sample = build(root, "跨页.zip", item)
    before = hashes([sample])
    with launch(exe, [sample], root/"profile", out, result) as w:
        # Keep an independent selection outside the drag.
        w.button(item(0), Access.ENTRY)
        pointer(w, item(3), wc.WM_LBUTTONDOWN)
        expect(w, {item(0): True, item(1): False, item(2): False, item(3): True})
        w.shot("01-start")
        w.wheel(24)
        until(lambda: len(rows(w)) > 5 and item(3) not in dict(rows(w)), "Anchor still visible")
        visible = rows(w)
        far = visible[len(visible)//2][0]
        end = int(far[4:9])
        require(end > len(visible), "Too short for a virtualized range")
        pointer(w, far, wc.WM_MOUSEMOVE)
        expect(w, {item(end-1): True, far: True, item(end+1): False})
        until(lambda: focus(w) == [far], "Wrong far end")
        w.shot("02-away")
        pointer(w, far, wc.WM_LBUTTONUP)
        totals(w, result, end-1, "03-total")
        w.wheel(-36)
        w.wait_for(item(0), Access.ENTRY)
        expect(w, {item(0): True, item(1): False, item(2): False, item(3): True, item(4): True})
        w.shot("04-return")
        # Repeat in reverse mode and restore the original selection on Escape.
        pointer(w, item(4), wc.WM_LBUTTONDOWN)
        expect(w, {item(3): True, item(4): False, item(5): True})
        w.wheel(24)
        w.wait_for(far, Access.ENTRY)
        pointer(w, far, wc.WM_MOUSEMOVE)
        expect(w, {item(end-1): False, far: False, item(end+1): False})
        w.shot("05-removed")
        w.key(wc.VK_ESCAPE)
        pointer(w, far, wc.WM_LBUTTONUP)
        expect(w, {item(end-1): True, far: True, item(end+1): False})
        until(lambda: focus(w) == [far], "Lost focus after undo")
        totals(w, result, end-1, "06-restored")
        result.update(last=end, count=end-1)
    unchanged(sample, before, result)


if __name__ == "__main__":
    raise SystemExit(main({"scroll_range": scroll_range}))
