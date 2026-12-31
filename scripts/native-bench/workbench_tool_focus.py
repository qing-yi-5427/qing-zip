"""Check actual keyboard return paths on private, ordinary tool sheets."""
import hashlib

import win32con as wc

from workbench import Access, archive, launch, main, require
from workbench_focus_windows import expect_focus

SEARCH = "搜索工具"


def begin(w, query):
    w.button("工具箱")
    w.button(SEARCH, Access.EDIT)
    expect_focus(w, SEARCH)
    w.input.text(query)


def return_to_search(w, tool, editor):
    w.wait_for(tool, Access.BUTTON)
    w.wait_for("清除搜索", Access.BUTTON)
    w.absent("分割文件")
    w.submit()
    w.wait_for(editor, Access.EDIT)
    if editor == "分卷大小":
        expect_focus(w, editor)
    w.shot("01-first")
    w.key(wc.VK_ESCAPE)
    w.wait_for(SEARCH, Access.EDIT)
    w.wait_for(tool, Access.BUTTON)
    w.wait_for("清除搜索", Access.BUTTON)
    w.absent("分割文件")
    w.shot("02-return")
    expect_focus(w, SEARCH)
    # Exercise the actual key target. The accessibility bit alone cannot
    # prove that the original search handles the next keypress.
    w.input.text("q")
    w.wait_for("未找到工具", Access.STATUS)
    w.key(wc.VK_BACK)
    w.wait_for(tool, Access.BUTTON)
    w.wait_for("清除搜索", Access.BUTTON)
    w.absent("分割文件")
    w.submit()
    w.wait_for(editor, Access.EDIT)
    w.key(wc.VK_ESCAPE)
    expect_focus(w, SEARCH)
    w.key(wc.VK_ESCAPE)
    w.absent("清除搜索")
    w.wait_for("分割文件", Access.BUTTON)
    w.shot("03-cleared")


def digest(exe, root, out, result):
    with launch(exe, [], root/"profile", out, result) as w:
        begin(w, "SHA-256   Hash")
        return_to_search(w, "文件校验值", "比对值")
    result.update(filtered=True, keyboard_return=True, reopened=True, cleared=True)


def volumes(exe, root, out, result):
    with launch(exe, [], root/"profile", out, result) as w:
        begin(w, "multipart")
        return_to_search(w, "创建分卷压缩包", "分卷大小")
    result.update(volume_initial_focus=True, keyboard_return=True, reopened=True, cleared=True)


def empty(exe, root, out, result):
    with launch(exe, [], root/"profile", out, result) as w:
        begin(w, "hashq")
        w.wait_for("未找到工具", Access.STATUS)
        w.submit()
        expect_focus(w, SEARCH)
        w.wait_for("未找到工具", Access.STATUS)
        w.key(wc.VK_BACK)
        w.wait_for("文件校验值", Access.BUTTON)
        w.absent("未找到工具")
        expect_focus(w, SEARCH)
        w.shot("01-corrected")
        w.button("清除搜索")
        expect_focus(w, SEARCH)
        w.wait_for("分割文件", Access.BUTTON)
    result.update(no_implicit_activation=True, editable_after_enter=True, clear_focus=True)


def current(exe, root, out, result):
    path = root/"current.zip"
    marker = "Keyboard returned to the selected file"
    original = archive({"first.txt": b"first", "selected.txt": marker.encode()})
    with path.open("xb") as stream:
        stream.write(original)
    with launch(exe, [path], root/"profile", out, result) as w:
        w.wait_for("first.txt", Access.ENTRY)
        w.button("selected.txt", Access.ENTRY)
        expect_focus(w, "selected.txt")
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("文件校验值", Access.MENU)
        w.wait_for("比对值", Access.EDIT)
        w.wait_for("文件  current.zip", Access.ENTRY)
        w.shot("01-archive")
        w.key(wc.VK_ESCAPE)
        expect_focus(w, "selected.txt")
        w.key(wc.VK_SPACE)
        w.wait_for(marker)
        w.wait_for("复制文本", Access.BUTTON)
        w.shot("02-target")
    require(path.read_bytes() == original, "Tool navigation changed the original")
    result.update(current_archive=True, selection_preserved=True,
                  original=hashlib.sha256(original).hexdigest())


if __name__ == "__main__":
    raise SystemExit(main({f.__name__: f for f in (digest, volumes, empty, current)}))
