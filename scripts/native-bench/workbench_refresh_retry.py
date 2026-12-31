"""Refresh a temporarily missing synthetic ZIP through its owned window.

The only moves are renames of two ordinary ZIPs created for the case, to new
names directly under its temporary root. Never overwrite, delete or open a
shell context menu. Never edit the members or invoke an external application.
"""
from __future__ import annotations

import win32con as wc

from browser import TREE_ITEM, hashes, only, zip_file
from workbench import Access, launch, main, require, until
from workbench_list_focus import inspect_selection


def rename_fixture(root, source, dest, expected):
    require(source.parent == dest.parent == root and source != dest, "Unexpected ZIP location")
    require(source.suffix == dest.suffix == ".zip" and not dest.exists(), "Expected new ZIP name")
    require(hashes([source])[source.name] == expected, "Temporary source bytes changed")
    source.rename(dest)  # On Windows, rename refuses an occupied destination.
    require(not source.exists() and hashes([dest])[dest.name] == expected,
            "Synthetic ZIP did not move intact")


def run(exe, root, out, result, retry):
    old = "project/old.txt"
    source = zip_file(root, "active.zip", {old: b"previous", "readme.txt": b"unchanged"})
    saved = root/"saved.zip"
    if retry:
        current = {"project/new.txt": b"current", "outside.txt": b"root"}
        visible = ("project/new.txt",)
    else:
        current = {"new.txt": b"current", "other/doc.txt": b"nested"}
        visible = ("new.txt", "other/")
    replacement = zip_file(root, "replacement.zip", current)
    before = hashes([source, replacement])
    expected = {saved.name: before[source.name], source.name: before[replacement.name]}
    with launch(exe, [source], root/"profile", out, result) as w:
        w.button("project", TREE_ITEM)
        only(w, old)
        w.button(old, Access.ENTRY)
        until(lambda: inspect_selection(w, [old]) == {old: True}, "Missing initial selection")
        w.shot("01-previous")
        rename_fixture(root, source, saved, expected[saved.name])
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("刷新", Access.MENU)
        w.wait_for("重试", Access.BUTTON)
        w.absent("输入密码")
        w.wait_for("找不到文件或文件夹。请确认位置和名称后重试。")
        w.absent("修复 ZIP…")
        w.shot("02-failed")
        w.button("技术信息", Access.BUTTON)
        def technical():
            return any(i.name.endswith("(os error 2)") for i in w.ax.snapshot())

        until(technical, "Original missing-file diagnosis unavailable")
        w.shot("02a-diagnostic")
        w.button("技术信息", Access.BUTTON)
        until(lambda: not technical(), "Technical details did not collapse")
        if not retry:
            w.key(wc.VK_ESCAPE)
            w.wait_for("刷新", Access.BUTTON)
            only(w, old)
            w.shot("03-stale")
        rename_fixture(root, replacement, source, expected[source.name])
        w.button("重试" if retry else "刷新", Access.BUTTON)
        only(w, *visible)
        w.absent("刷新")
        w.absent("选中项的更多操作")
        w.shot("04-current")
        only(w, *visible)
        require(inspect_selection(w, visible) == dict.fromkeys(visible, False),
                "A stale selection followed the replacement ZIP")
    after = hashes(sorted(root.glob("*.zip")))
    require(after == expected, "Refresh changed the original, replacement, or ZIP set")
    result.update(before=before, after=after, visible=visible, retry=retry)


def retry(exe, root, out, result):
    run(exe, root, out, result, True)


def fallback(exe, root, out, result):
    run(exe, root, out, result, False)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (retry, fallback)}))
