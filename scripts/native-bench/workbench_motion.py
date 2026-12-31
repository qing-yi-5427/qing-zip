"""Verify reduced motion using window-local phase marks and the actual policy."""
import ctypes
from functools import partial
import win32con as wc

from creation_controls import seed
from workbench import Access, main, require
from workbench_compact import traced


def decoration(exe, root, out, result, *, reduce):
    allowed = ctypes.c_int()
    enabled = bool(ctypes.windll.user32.SystemParametersInfoW(
        0x1042, 0, ctypes.byref(allowed), 0) and allowed.value)
    seed(root/"profile", reduceMotion=reduce)
    with traced(exe, [], root, out, result, workspace=True) as w:
        w.button("新建压缩包", Access.BUTTON)
        w.wait_for("开始压缩", Access.BUTTON)
        w.shot("01-dialog", settle=.32)
        w.key(wc.VK_ESCAPE)
        w.wait_for("打开压缩包", Access.BUTTON)
        w.button("工具箱", Access.BUTTON)
        w.wait_for("搜索工具", Access.EDIT)
        w.shot("02-tools", settle=.32)
    marks = result["marks_us"]
    if reduce or not enabled:
        require("decoration_start" not in marks and "decoration_settled" not in marks,
                "Unexpected animation frames")
        if reduce:
            require("decoration_reduced" in marks, "Reduced-motion preference did not reach view")
    else:
        start = marks["decoration_start"]
        end = marks["decoration_settled"]
        require(start >= marks["view_built"] and end-start >= 99_000,
                "Expected a full, finite transition")
        result.update(first_transition_us=end-start)
    result.update(reduce=reduce, system_animations=enabled)


if __name__ == "__main__":
    raise SystemExit(main({name: partial(decoration, reduce=value)
                          for name, value in (("system", False), ("reduced", True))}))
