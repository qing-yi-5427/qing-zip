"""Search the compact toolbox using descriptions from 0.18.

Use private desktop messages only. Never open the shell settings or RAR
recovery tools. The only submitted action opens the blank checksum form.
"""
from functools import partial

import win32con as wc

from workbench import Access, launch, main
from workbench_focus_windows import characters, expect_focus


SEARCH = "搜索工具"


def description(query, label, exe, root, out, result):
    with launch(exe, [], root/"profile", out, result) as w:
        w.button("工具箱")
        w.button(SEARCH, Access.EDIT)
        # Wait for a non-match first. Otherwise a passing intermediate prefix
        # (e.g. 哈希 before 哈希值) could hide a broken full-text query.
        characters(w, SEARCH, query + "!")
        w.wait_for("未找到工具", Access.STATUS)
        expect_focus(w, SEARCH)
        w.key(wc.VK_BACK)
        w.wait_for("找到 1 个工具", Access.STATUS)
        w.wait_for(label, Access.BUTTON)
        w.absent("创建分卷压缩包")
        expect_focus(w, SEARCH)
        w.shot("01-found")
        if label == "文件校验值":
            w.submit()
            w.wait_for("比对值", Access.EDIT)
            w.shot("02-checksum")
            w.key(wc.VK_ESCAPE)
            w.wait_for("找到 1 个工具", Access.STATUS)
            w.wait_for(label, Access.BUTTON)
            expect_focus(w, SEARCH)
        w.button("清除搜索")
        w.wait_for("分割文件", Access.BUTTON)
        w.wait_for("核对 SHA-256 清单", Access.BUTTON)
        w.absent("清除搜索")
        expect_focus(w, SEARCH)
        w.shot("03-cleared")
    result.update(query=query, only_match=label, cleared=True)


if __name__ == "__main__":
    raise SystemExit(main({
        "recovery": partial(description, "恢复卷", "恢复 RAR"),
        "checksum": partial(description, "sHa-256   哈希值", "文件校验值"),
        "formats": partial(description, "压缩格式", "格式支持"),
        "shell": partial(description, "右键操作", "右键菜单"),
    }))
