"""Repeated 100k-member opens in one isolated process, with an ordinary ZIP tab retained."""
import ctypes as c
from functools import partial
import time

import win32con as wc

from browser import hashes, only, title, zip_file
from browser_scale import fixture
from metrics import idle, job_memory
from workbench import Access, launch, main, require, until
from workbench_focus import focus
from workbench_handoff import client, selection_sheet, tabs
from workbench_large_list import COUNT, build, item


def snapshot(app):
    # Memory is measured for all job members. GUI resources belong to the window owner.
    data = job_memory(app)
    handle = c.c_void_p(int(app.process))
    count = c.c_ulong()
    require(c.windll.kernel32.GetProcessHandleCount(handle, c.byref(count)), "No handle count")
    data.update(handles=count.value, gdi=c.windll.user32.GetGuiResources(handle, 0),
                user=c.windll.user32.GetGuiResources(handle, 1))
    return data


def repeated(exe, root, out, result, *, count=COUNT, cycles=20):
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Isolated native build required")
    folder = root / "sender"
    folder.mkdir()
    anchor = zip_file(root, "基础.zip", {"first.txt": b"one", "second.txt": b"two"})
    source = (build(folder, "再次打开.zip", item) if count == COUNT else
              fixture(folder, "再次打开.zip", (item((i*31033) % count) for i in range(count))))
    inputs = [anchor, source]
    before = hashes(inputs)
    rounds = result["rounds"] = []
    with launch(exe, [anchor], root / "profile", out, result) as w:
        only(w, "first.txt", "second.txt")
        result["initial"] = idle(w.app, 3)
        w.shot("00-anchor")
        for i in range(1, cycles + 1):
            selection_sheet(w, "first.txt")
            client(w, folder, [source.name])
            start = time.perf_counter()
            w.key(wc.VK_ESCAPE)
            w.wait_for(item(0), Access.ENTRY)
            row = dict(index=i, visible_ms=round(1000*(time.perf_counter()-start), 2))
            rounds.append(row)
            tabs(w, [anchor.name, source.name])
            w.button(item(0), Access.ENTRY)
            w.key(wc.VK_END)
            until(lambda: focus(w) == [item(count-1)], "Last member not focused", 6)
            row["full"] = snapshot(w.app)
            if i in (1, cycles//2, cycles):
                w.shot(f"{i:02}-end")
            # Move the keyboard focus from the small tab onto the large tab.
            # Use the named tab command only after confirming the active list.
            w.button(anchor.name, Access.TAB)
            title(w, anchor.name)
            w.key(wc.VK_RIGHT)
            title(w, source.name)
            until(lambda: focus(w) == [source.name], "Tab not focused after Right", 3)
            w.key(wc.VK_APPS)
            w.button("关闭标签", Access.MENU)
            w.absent(source.name)
            title(w, anchor.name)
            only(w, "first.txt", "second.txt")
            tabs(w, [anchor.name])
            row["closed"] = snapshot(w.app)
            time.sleep(.75)
            row["settled"] = snapshot(w.app)
            require(row["settled"]["private_bytes"] < 2 * 1024 ** 3, "Stop at job memory limit")
            if i in (1, cycles//2, cycles):
                w.shot(f"{i:02}-closed")
        result["quiet"] = idle(w.app, 45)
        require(result["quiet"]["stable_processes"], "Unstable process tree after last close")
        only(w, "first.txt", "second.txt")
        w.shot("final-idle")
    require(hashes(inputs) == before, "Archive bytes changed after browsing")
    result.update(unchanged=True, members=count)


if __name__ == "__main__":
    raise SystemExit(main({"repeated": repeated,
                           "small": partial(repeated, count=1200, cycles=100),
                           "large": partial(repeated, cycles=100)}))
