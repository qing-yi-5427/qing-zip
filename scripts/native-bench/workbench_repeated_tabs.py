"""Repeated 100k-member opens in one isolated process, with an ordinary ZIP tab retained."""
import time

import win32con as wc

from browser import hashes, only, title, zip_file
from metrics import idle, job_memory
from workbench import Access, launch, main, require, until
from workbench_focus import focus
from workbench_handoff import client, selection_sheet, tabs
from workbench_large_list import COUNT, build, item


def repeated(exe, root, out, result):
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Isolated native build required")
    folder = root / "sender"
    folder.mkdir()
    anchor = zip_file(root, "基础.zip", {"first.txt": b"one", "second.txt": b"two"})
    source = build(folder, "再次打开.zip", item)
    inputs = [anchor, source]
    before = hashes(inputs)
    rounds = result["rounds"] = []
    with launch(exe, [anchor], root / "profile", out, result) as w:
        only(w, "first.txt", "second.txt")
        result["initial"] = idle(w.app, 3)
        w.shot("00-anchor")
        for i in range(1, 21):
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
            until(lambda: focus(w) == [item(COUNT-1)], "Last member not focused", 6)
            row["full"] = job_memory(w.app)
            if i in (1, 10, 20):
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
            row["closed"] = job_memory(w.app)
            time.sleep(.75)
            row["settled"] = job_memory(w.app)
            require(row["settled"]["private_bytes"] < 2 * 1024 ** 3, "Stop at job memory limit")
            if i in (1, 10, 20):
                w.shot(f"{i:02}-closed")
        result["quiet"] = idle(w.app, 45)
        require(result["quiet"]["stable_processes"], "Unstable process tree after last close")
        only(w, "first.txt", "second.txt")
        w.shot("21-idle")
    require(hashes(inputs) == before, "Archive bytes changed after browsing")
    result.update(unchanged=True, members=COUNT)


if __name__ == "__main__":
    raise SystemExit(main({"repeated": repeated}))
