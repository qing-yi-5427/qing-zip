"""Private F6 desktop checks for ordinary, newly generated local files only.

No chooser, shell, clipboard, association, move, overwrite or archive transfer.
Input is posted only to verified local HWNDs. This does not test an IME.
"""
from __future__ import annotations

from contextlib import contextmanager
from hashlib import sha256
import json
import os
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]

import win32con as wc
import win32gui

from workbench import Access, cached_observation, launch, main, require, until
from workbench_focus_windows import FILES, auxiliary, characters, expect_focus, files as archive_panes, row


def guard(exe, root, out):
    require(root.resolve().is_relative_to(ROOT / "evidence"), "Expected the private evidence temp area")
    require(out.resolve().is_relative_to(ROOT / "evidence"), "Expected an evidence output directory")
    require(exe.is_relative_to(ROOT) and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Expected an isolated GPUI candidate")


@contextmanager
def panes(exe, root, out, result):
    home = root / "home"
    home.mkdir()
    with patch.dict(os.environ, {"USERPROFILE": str(home), "HOME": str(home)}):
        with launch(exe, [], root / "profile", out, result) as work:
            work.wait_for("主菜单", Access.BUTTON)
            work.key(wc.VK_F6)
            with auxiliary(work, FILES) as w:
                for side in "左右":
                    w.wait_for(f"{side}侧文件夹路径 此电脑", Access.EDIT)
                    w.wait_for(f"{side}侧 刷新  Ctrl+R", Access.BUTTON)
                yield w


def navigate(w, side, folder, quoted=False):
    field = f"{side}侧文件夹路径 此电脑"
    w.button(field, Access.EDIT)
    expect_focus(w, field)
    value = f'"{folder}"' if quoted else str(folder)
    # The common text helper rightly rejects non-printable characters in
    # ordinary labels. A trailing U+3000 is intentional in this path fixture.
    require(all(ord(c) < 65536 and (c.isprintable() or c == "\u3000") for c in value),
            "Unexpected path characters")
    w.app.check(w.hwnd)
    for c in value:
        win32gui.PostMessage(w.hwnd, wc.WM_CHAR, ord(c), 1)
    w.record["actions"].append(["WM_CHAR", value])
    w.submit()
    w.wait_for(f"{side}侧文件夹路径 {folder}", Access.EDIT)
    w.wait_for(f"{side}侧 刷新  Ctrl+R", Access.BUTTON)


def put(path, data):
    with path.open("xb") as stream:
        stream.write(data)


def inventory(folder):
    result = {}
    for path in folder.iterdir():
        require(path.is_file(), "Unexpected directory in ordinary sample")
        result[path.name] = (path.stat().st_ino, sha256(path.read_bytes()).hexdigest())
    return result


def address(exe, root, out, result):
    guard(exe, root, out)
    plain, spaced = root / "项目", root / "项目\u3000"
    plain.mkdir()
    spaced.mkdir()
    put(plain / "plain.txt", b"unspaced")
    put(spaced / "spaced.txt", b"spaced")
    before = [inventory(p) for p in (plain, spaced)]
    with panes(exe, root, out, result) as w:
        navigate(w, "左", spaced)
        navigate(w, "右", plain, quoted=True)
        for side in "左右":
            w.wait_for(f"{side}侧，1 项，已选 0 项")
        result["visible"] = [row(w, "左", "spaced.txt"), row(w, "右", "plain.txt")]
        w.shot("01-distinct-unicode-paths")
    require([inventory(p) for p in (plain, spaced)] == before, "Address entry changed the fixture")
    result.update(preserved=True, fullwidth_suffix=True, quoted_sibling=True)


def location_label(path):
    return "右侧文件夹路径 " + str(path)


def edit(w, current, target, *, escape=False):
    field = location_label(current)
    w.button(field, Access.EDIT)
    characters(w, field, f'  "{target}"  ')
    expect_focus(w, field)
    w.key(wc.VK_ESCAPE if escape else wc.VK_RETURN)


def where(w, folder, item):
    w.wait_for(location_label(folder), Access.EDIT)
    row(w, "右", item)
    row(w, "左", "inside")


def address_history(exe, root, out, result):
    guard(exe, root, out)
    second = root / "资料 副本"
    second.mkdir()
    item = second / "说明 2026.txt"
    data = "只核对目录，不调用外部程序".encode()
    put(item, data)
    identity = (second.stat().st_ino, item.stat().st_ino)

    with archive_panes(exe, root, out, result) as (w, first):
        where(w, first, "outside")
        edit(w, first, second, escape=True)
        where(w, first, "outside")
        w.shot("01-discard")

        edit(w, first, second)
        where(w, second, item.name)
        w.key(wc.VK_HOME)
        expect_focus(w, row(w, "右", item.name))
        w.shot("02-unicode")
        w.button("右侧 后退  Alt+←")
        where(w, first, "outside")
        w.button("右侧 前进  Alt+→")
        where(w, second, item.name)
        w.shot("03-restored")

        # A regular file in the address editor is not an open-file action.
        # Never use a missing path or a shell context menu as the error case.
        edit(w, second, item)
        w.wait_for("右侧 详情", Access.BUTTON)
        where(w, second, item.name)
        alert = "右侧 不是文件夹"
        w.wait_for(alert)
        w.shot("04-address-error")
        w.button("右侧 详情", Access.BUTTON)
        w.wait_for("操作详情")
        w.wait_for("不是文件夹")
        w.absent(alert)
        w.shot("05-reason")
        w.key(wc.VK_ESCAPE)
        w.absent("操作详情")
        w.wait_for(alert)

        edit(w, second, first / "outside")
        where(w, first / "outside", "local.txt")
        w.absent("右侧 详情")
        w.absent(alert)
        w.button("右侧 后退  Alt+←")
        where(w, second, item.name)
        w.absent(alert)
        w.shot("06-history-after-error")

    require(identity == (second.stat().st_ino, item.stat().st_ino)
            and list(second.iterdir()) == [item] and item.read_bytes() == data,
            "Folder, identity or content changed")
    result.update(contents=sha256(data).hexdigest(), unchanged=True,
                  history_after_error=True, alert=alert)


def filter_row(w, side, name):
    w.button(f"{side}侧 搜索  Ctrl+F", Access.BUTTON)
    characters(w, f"{side}侧搜索此位置", name)
    w.wait_for(f"{side}侧，1 项，已选 0 项")
    w.submit()
    w.key(wc.VK_HOME)
    w.wait_for(f"{side}侧，1 项，已选 1 项")
    label = row(w, side, name)
    expect_focus(w, label)
    return label


@cached_observation
def selected_rows(w):
    ax = w.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    query = ax.client.CreateCacheRequest()
    prop = getattr(api, "UIA_SelectionItemIsSelectedPropertyId", 30079)
    for key in (api.UIA_ProcessIdPropertyId, api.UIA_ControlTypePropertyId, api.UIA_NamePropertyId, prop):
        query.AddProperty(key)
    items = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    selected = []
    for index in range(items.Length):
        item = items.GetElement(index)
        if (item.CachedProcessId == ax.app.pid and item.CachedControlType == Access.ENTRY
                and item.GetCachedPropertyValue(prop) is True):
            selected.append(item.CachedName)
    return sorted(selected)


def verify_selection(w, *labels):
    until(lambda: selected_rows(w) == sorted(labels), f"Unexpected pane selection, expected {labels}", 4)
    w.record.setdefault("selected_rows", []).append(sorted(labels))


def create(exe, root, out, result):
    guard(exe, root, out)
    folder = root / "同一目录"
    folder.mkdir()
    for i in range(1000):
        put(folder / f"r{i:04d}.txt", f"original-{i}".encode("ascii"))
    original = inventory(folder)
    name = "zz-new-1000.txt"
    target = folder / name
    require(len(original) == 1000 and not target.exists(), "Expected one complete native page")
    with panes(exe, root, out, result) as w:
        for side in "左右":
            navigate(w, side, folder)
            w.wait_for(f"{side}侧，1000 项，已选 0 项")
        left = filter_row(w, "左", "r0007.txt")
        right = filter_row(w, "右", "r0013.txt")
        verify_selection(w, left, right)
        w.shot("01-independent-filters")
        w.button("右侧 新建", Access.BUTTON)
        w.button("新建文件", Access.MENU)
        w.wait_for("文件名称", Access.EDIT)
        w.wait_for(str(folder))
        characters(w, "文件名称", name)
        require(not target.exists(), "Unexpected pre-existing output")
        w.shot("02-new-ordinary-file")
        w.submit()
        w.absent("文件名称")
        w.wait_for(f"已创建 {name}。")
        w.wait_for("右侧，1001 项，已选 1 项")
        w.wait_for("左侧，匹配 1 项，已加载 1000 / 1001，已选 1 项")
        w.wait_for("左侧搜索此位置", Access.EDIT)
        new = row(w, "右", name)
        expect_focus(w, new)
        verify_selection(w, left, new)
        require(target.is_file() and target.read_bytes() == b"", "Expected an ordinary empty file")
        created_id = target.stat().st_ino
        w.shot("03-cross-page-and-passive-pane")
        w.key(wc.VK_TAB)
        expect_focus(w, left)
        verify_selection(w, left, new)
        w.wait_for(f"已创建 {name}。")
        w.shot("04-preserved-other-cursor")
    final = inventory(folder)
    require(final.pop(name) == (created_id, sha256(b"").hexdigest()), "Changed creation after close")
    require(final == original, "Changed an original file or unexpected output")
    result.update(created=name, original_count=len(original), active_page_items=1001,
                  passive_page_items=1000, retained_selection=left,
                  original_manifest_sha256=sha256(json.dumps(original, sort_keys=True).encode()).hexdigest())


if __name__ == "__main__":
    raise SystemExit(main({"address": address, "create": create, "address_history": address_history}))
