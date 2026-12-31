"""Verify the first search keystrokes without waiting for a repaint.

Only local messages for our verified private HWND and ordinary synthetic files.
Digit keys exercise GPUI's WM_KEYDOWN -> TranslateMessage route. The direct
WM_CHAR control waits for accessibility focus because it bypasses key dispatch.
"""
from __future__ import annotations

import time

import win32con as wc

from browser import hashes, only, zip_file
from workbench import Access, launch, main, require, until

FIND = "搜索名称或路径"


def scenario(method):
    def run(exe, root, out, result):
        name = "2194.txt"
        # Missing, duplicate or reordered digits cannot match the same set.
        members = [name, "194.txt", "294.txt", "214.txt", "219.txt", "2914.txt"]
        source = zip_file(root, "numbers.zip", {member: b"entry" for member in members})
        result["originals"] = hashes([source])
        try:
            with launch(exe, [source], root / "profile", out, result) as w:
                w.wait_for(name, Access.ENTRY)
                w.shot("01-initial")
                point = w.ax.point(FIND, Access.EDIT)
                typing = []
                if method == "keyboard":
                    start = w.input.key(wc.VK_F3)
                else:
                    start = w.input.click(*point)
                if method == "committed":
                    until(lambda: any(n.focus and n.role == Access.EDIT and n.name == FIND
                                      for n in w.ax.snapshot()), "Missing search focus")
                    typing.append(w.input.text("2194"))
                else:
                    # No sleeps, UIA calls or frame waits between click/F3 and text.
                    for digit in "2194":
                        typing.append(w.input.key(ord(digit)))
                result["method"] = method
                result["offset_ms"] = [round((at - start) * 1000, 3) for at in typing]
                w.record["actions"].append([method, "2194"])
                only(w, name)
                result["observed_ms"] = round((time.perf_counter() - start) * 1000, 3)
                require(w.wait_for(FIND, Access.EDIT).focus, "Lost keyboard focus")
                w.shot("02-search")
                only(w, name)
                w.key(wc.VK_ESCAPE)
                w.wait_for("2914.txt", Access.ENTRY)
                w.shot("03-restored")
        finally:
            require(hashes([source]) == result["originals"], "ZIP changed during search")
    return run


if __name__ == "__main__":
    raise SystemExit(main({mode: scenario(mode) for mode in ("click", "keyboard", "committed")}))
