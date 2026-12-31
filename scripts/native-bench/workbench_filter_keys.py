"""Two-stage Escape on a private toolbox using owned-window messages only.

These messages cannot exercise physical Ctrl/Shift state. No global input,
keyboard state changes, external actions or file selections are needed.
"""
import win32con as wc

from workbench import Access, launch, main, until
from workbench_focus_windows import expect_focus
from workbench_tool_return import SEARCH, private


def escape(exe, root, out, result):
    profile = root/"profile"
    with launch(exe, [], profile, out, result) as w:
        private(w, exe, profile)
        w.button("工具箱", Access.BUTTON)
        w.button(SEARCH, Access.EDIT)
        expect_focus(w, SEARCH)
        w.input.text("multipart")
        w.wait_for("创建分卷压缩包", Access.BUTTON)
        w.absent("分割文件")
        w.shot("01-filtered")
        w.key(wc.VK_ESCAPE)
        w.absent("清除搜索")
        w.absent("创建分卷压缩包")
        w.wait_for("分割文件", Access.BUTTON)
        expect_focus(w, SEARCH)
        # No second click. The first Escape must leave an editable empty field.
        w.input.text("SHA-256 hash")
        w.wait_for("找到 1 个工具", Access.STATUS)
        w.wait_for("文件校验值", Access.BUTTON)
        w.absent("核对 SHA-256 清单")
        expect_focus(w, SEARCH)
        w.shot("02-retyped")
        w.key(wc.VK_ESCAPE)
        w.absent("清除搜索")
        w.wait_for("分割文件", Access.BUTTON)
        expect_focus(w, SEARCH)
        w.key(wc.VK_ESCAPE)
        until(lambda: any(i.name == SEARCH and i.role == Access.EDIT and not i.focus
                          for i in w.ax.snapshot()), "Empty search kept keyboard focus")
        w.wait_for("分割文件", Access.BUTTON)
        w.shot("03-left-search")
        # A real workbench shortcut, no modifier emulation or shell actions.
        w.key(wc.VK_F1)
        w.wait_for("项目代码  MIT License")
        w.shot("04-workbench-key")
        w.key(wc.VK_ESCAPE)
        w.wait_for(SEARCH, Access.EDIT)
        w.wait_for("分割文件", Access.BUTTON)
        w.absent("清除搜索")
    result.update(typed_after_escape=True, empty_escape_left_field=True, f1_opened_about=True)


if __name__ == "__main__":
    raise SystemExit(main({"escape": escape}))
