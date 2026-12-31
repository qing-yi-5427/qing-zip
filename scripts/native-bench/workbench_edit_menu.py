"""Text menus in owned native fields. All text stays in the app-local slot."""
from __future__ import annotations

from hashlib import md5, sha1, sha256
from zlib import crc32

import win32api
import win32con as wc
import win32gui

from host import digest
from workbench import Access, launch, main, require, same_archive
from workbench_changes import CONTENTS, DOCUMENT, comment_body, commented, review
from workbench_digests import add, focused
from workbench_encrypted import form
from workbench_focus import sample
from workbench_preview_selection import verify_private
from workbench_protected_fields import metadata

ORDINARY = ["撤销", "重做", "剪切", "复制", "粘贴", "删除", "全选"]
PROTECTED = ["粘贴", "删除", "全选"]


def menu(w, label, *, keyboard=False, protected=False):
    w.ax.request_enablement()
    if keyboard:
        focused(w, label)
        w.key(wc.VK_APPS)
    else:
        x, y = w.ax.point(label, Access.EDIT)
        x, y = round(x*w.input.scale), round(y*w.input.scale)
        w.app.check(w.hwnd)
        _, _, width, height = win32gui.GetClientRect(w.hwnd)
        require(0 <= x < width and 0 <= y < height, "Menu point outside client")
        point = win32api.MAKELONG(x, y)
        for event, flags in [(wc.WM_RBUTTONDOWN, wc.MK_RBUTTON), (wc.WM_RBUTTONUP, 0)]:
            w.app.check(w.hwnd)
            win32gui.PostMessage(w.hwnd, event, flags, point)
        w.record["actions"].append(["field-menu", label, x, y])
    w.wait_for("粘贴", Access.MENU)
    items = w.ax.snapshot()
    require([it.name for it in items] == (PROTECTED if protected else ORDINARY)
            and all(it.role == Access.MENU for it in items), "Unexpected command scope")
    for it in items:
        w.ax.point(it.name, Access.MENU)
    result = {it.name: it.enabled for it in items}
    require(result["粘贴"] is True, "Paste must be enabled without a clipboard read")
    w.record.setdefault("field_menus", []).append(dict(label=label, keyboard=keyboard,
                                                          available=result))
    return result


def choose(w, name, field):
    require(w.wait_for(name, Access.MENU).enabled is True, "Disabled command " + name)
    w.button(name, Access.MENU)
    focused(w, field)


def rename(exe, root, out, result):
    path, contents, _ = sample(root)
    profile = root/"profile"
    field = "包内完整名称"
    with launch(exe, [path], profile, out, result) as w:
        verify_private(w, exe, profile)
        w.button("example.txt", Access.ENTRY)
        w.key(wc.VK_F2)
        focused(w, field)
        w.input.text("delivery.txt")
        state = menu(w, field)
        require(not state["复制"] and not state["剪切"] and state["撤销"], "No selection expected")
        w.shot("01-pointer")
        choose(w, "全选", field)
        state = menu(w, field, keyboard=True)
        require(state["复制"] and state["剪切"] and state["删除"], "Select all did not persist")
        w.key(wc.VK_HOME)
        w.key(wc.VK_DOWN)
        require(w.wait_for("剪切", Access.MENU).focus, "Keyboard did not skip disabled redo")
        w.shot("02-keyboard")
        w.key(wc.VK_RETURN)
        focused(w, field)
        state = menu(w, field)
        require(not state["全选"], "Cut did not remove selected text")
        choose(w, "撤销", field)
        state = menu(w, field, keyboard=True)
        require(state["重做"] and state["复制"], "Undo did not restore text selection")
        choose(w, "重做", field)
        state = menu(w, field)
        require(not state["全选"], "Redo did not remove selected text")
        choose(w, "粘贴", field)
        menu(w, field)
        w.key(wc.VK_ESCAPE)
        focused(w, field)
        w.shot("03-restored")
        w.key(wc.VK_RETURN)
        w.wait_for("delivery.txt", Access.ENTRY)
        w.shot("04-saved")
        contents["delivery.txt"] = contents.pop("example.txt")
        same_archive(path, contents)
    result.update(keyboard=True, cut_paste=True, undo_redo=True, contents_verified=True)


def digests(exe, root, out, result):
    # Paste the application's complete result into a separate, disposable comment,
    # then decode it independently from the archive to check exact text and CRLF.
    target = commented(root, b"")
    body, _ = comment_body(target)
    path = root/"check.txt"
    payload = b"Daily\r\n"
    path.write_bytes(payload)
    sums = dict(CRC32=f"{crc32(payload):08x}", MD5=md5(payload).hexdigest(),
                SHA1=sha1(payload).hexdigest(), SHA256=sha256(payload).hexdigest())
    profile = root/"profile"
    field = "比对校验值"
    with launch(exe, [target], profile, out, result) as w:
        verify_private(w, exe, profile)
        w.wait_for(DOCUMENT, Access.ENTRY)
        w.button("工具箱")
        w.button("文件校验值")
        add(w, path)
        w.button("计算")
        w.button(f"SHA256    {path}", Access.ENTRY)
        w.button("复制选中的值", Access.BUTTON)
        w.wait_for("已复制校验值")
        menu(w, field)
        choose(w, "粘贴", field)
        w.wait_for(f"SHA256    一致    {path}", Access.ENTRY)
        w.shot("01-compared")
        w.button("复制全部结果", Access.BUTTON)
        w.wait_for("已复制全部校验结果")
        menu(w, field)
        choose(w, "粘贴", field)
        w.wait_for(f"SHA256    一致    {path}", Access.ENTRY)
        w.shot("02-refused-multiline", .1)
        w.key(wc.VK_ESCAPE)
        w.wait_for("文件校验值", Access.BUTTON)
        w.button(target.name, Access.TAB)
        review(w)
        menu(w, "注释")
        choose(w, "粘贴", "注释")
        w.shot("03-multiline")
        w.button("保存", Access.BUTTON)
        w.wait_for(DOCUMENT, Access.ENTRY)
    after, raw = comment_body(target)
    lines = raw.decode("utf-8").split("\r\n")
    require(len(lines) == 5 and lines[0] == str(path)
            and dict(line.split(": ", 1) for line in lines[1:]) == sums,
            "Clipboard result text differs from independent digests")
    require(after == body and path.read_bytes() == payload, "Unrelated data changed")
    same_archive(target, CONTENTS)
    result.update(single_verified=True, all_verified=True, raw_sha256=sha256(raw).hexdigest())


def protected(exe, root, out, result):
    source = root/"plain.txt"
    source.write_bytes(b"known data")
    profile = root/"profile"
    before = digest(source)
    with launch(exe, ["--compress-files", source], profile, out, result) as w:
        verify_private(w, exe, profile)
        form(w, "zip")
        for name in ("密码", "确认密码"):
            metadata(w, name, Access.EDIT, protected=True)
            w.button(name, Access.EDIT)
            w.input.text("sample")
            menu(w, name, protected=True)
            choose(w, "全选", name)
            state = menu(w, name, keyboard=True, protected=True)
            require(state["删除"], "Expected selected test characters")
            w.key(wc.VK_ESCAPE)
            focused(w, name)
        w.shot("01-protected")
        w.button("显示密码")
        for name in ("密码", "确认密码"):
            metadata(w, name, Access.EDIT, protected=True)
            menu(w, name, protected=True)
            w.key(wc.VK_ESCAPE)
            focused(w, name)
        w.button("显示密码")
        menu(w, "确认密码", protected=True)
        w.shot("02-limited")
        w.key(wc.VK_ESCAPE)
    require(digest(source) == before and [p for p in root.iterdir() if p.is_file()] == [source],
            "Unexpected archive creation")
    result.update(always_protected=True, inputs_unchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (rename, digests, protected)}))
