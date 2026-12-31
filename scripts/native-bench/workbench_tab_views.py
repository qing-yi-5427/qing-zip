"""Check independent archive viewports and relative vs. whole-archive scopes.

Use only ordinary synthetic ZIPs and the workbench's own HWND and desktop.
Verify edit focus before sending ASCII. No global input or file operations
on the archives outside the private fixture.
"""
from __future__ import annotations

import win32con as wc
import win32gui

from browser import TREE_ITEM, configure, drag, entries, hashes, only, title, view, zip_file
from creation_controls import seed
from workbench import Access, launch, main, require, until
from workbench_focus import focus
from workbench_list_focus import inspect_selection

FIND = "搜索名称或路径"
HEADER = "按名称排序"
LAST = "按注释排序"


def tab(w, path, *, restore=False):
    w.button(path.name, Access.TAB)
    title(w, path.name)
    until(lambda: focus(w) == [path.name], "Missing tab focus", 3)
    if restore:
        # Leave the strip for the previous item without opening it.
        w.key(wc.VK_ESCAPE)


def selection(w, name, peer):
    expected = {name: True, peer: False}
    until(lambda: focus(w) == [name] and inspect_selection(w, expected) == expected,
          f"Incorrect row focus or selection for {name}", 3)


def headings(w):
    return {n.name: n.rect for n in w.ax.snapshot() if n.role == Access.BUTTON
            and n.name.startswith("按") and n.name.endswith("排序")}


def layout(exe, root, out, result):
    profile = root / "profile"
    seed(profile, iconSize=144, reduceMotion=True)
    a = zip_file(root, "明细.zip", {f"row-{i:03d}.txt": b"first" for i in range(640)})
    b = zip_file(root, "平铺.zip", {"group/a.txt": b"a", "group/b.txt": b"b", "peer.txt": b"p"})
    sources = [a, b]
    before = hashes(sources)
    with launch(exe, sources, profile, out, result) as w:
        w.wait_for(b.name, Access.TAB)
        tab(w, a)
        w.wait_for("row-000.txt", Access.ENTRY)
        configure(w, "显示全部")
        scale = w.input.scale
        _, _, width, height = win32gui.GetClientRect(w.hwnd)
        start = headings(w)
        name = w.wait_for(HEADER, Access.BUTTON).rect
        y = height - 41 * scale
        drag(w, (name[2] + 25 * scale, y), (width - 16 * scale, y))
        last = w.wait_for(LAST, Access.BUTTON).rect
        require(name[2] < last[0] < last[2] <= width and start != headings(w),
                "The first tab never scrolled horizontally")
        w.wheel(24)
        w.absent("row-000.txt")
        w.shot("01-away", .35)
        visible = entries(w)
        require(len(visible) > 5, "Insufficient visible rows")
        selected, peer = visible[2][0], visible[3][0]
        w.button(selected, Access.ENTRY)
        selection(w, selected, peer)
        w.shot("02-details")
        result.update(origin=entries(w), scrolled=headings(w), selected=selected)

        tab(w, b)
        only(w, "group/", "peer.txt")
        require(headings(w) == start, "The other tab inherited the horizontal offset")
        view(w, "平铺子目录")
        flat = ["group/", "peer.txt", "group/a.txt", "group/b.txt"]
        only(w, *flat)
        view(w, "大图标")
        w.wait_for("图标大小 144 像素")
        w.button("放大图标", Access.BUTTON)
        w.wait_for("图标大小 160 像素")
        w.button("group/b.txt", Access.ENTRY)
        selection(w, "group/b.txt", "group/a.txt")
        w.shot("03-flat")
        result["tiles"] = entries(w)

        tab(w, a, restore=True)
        until(lambda: entries(w) == result["origin"] and headings(w) == result["scrolled"],
              "Vertical offset, horizontal offset or detail layout changed")
        selection(w, selected, peer)
        w.shot("04-details-back")
        tab(w, b, restore=True)
        w.wait_for("图标大小 160 像素")
        only(w, *flat)
        until(lambda: entries(w) == result["tiles"], "Flat grid coordinates changed")
        selection(w, "group/b.txt", "group/a.txt")
        w.shot("05-flat-back")
    require(hashes(sources) == before, "View switching modified an archive")
    result.update(originals=before)


def search(w, text):
    w.button(FIND, Access.EDIT)
    until(lambda: focus(w) == [FIND], "Search edit field is not focused", 3)
    w.input.text(text)
    w.record["actions"].append(["query", text])


def relative(exe, root, out, result):
    report, no = "Base/Report.txt", "Base/Inner/"
    first, second = "Base/Inner/Match.txt", "Other/Inner/Match.txt"
    a = zip_file(root, "路径.zip", {report: b"root", first: b"first", second: b"second"})
    b = zip_file(root, "对照.zip", {"peer.txt": b"peer"})
    before = hashes([a, b])
    with launch(exe, [a, b], root / "profile", out, result) as w:
        w.wait_for(b.name, Access.TAB)
        tab(w, a)
        w.button("Base", TREE_ITEM)
        only(w, report, no)
        w.button(report, Access.ENTRY)
        selection(w, report, no)
        w.shot("01-origin")
        result["origin"] = entries(w)
        search(w, "bASE/iNNer/mAtCh.TXT")
        # The current directory prefix must never match a relative query.
        only(w)
        w.shot("02-empty", .35)
        only(w)
        w.button("目录及子目录", Access.BUTTON)
        w.wait_for("全包", Access.BUTTON)
        only(w, first)
        w.button(first, Access.ENTRY)
        until(lambda: focus(w) == [first], "Lost search result focus")
        w.shot("03-whole")
        tab(w, b)
        only(w, "peer.txt")
        w.absent("清除搜索")
        tab(w, a, restore=True)
        only(w, first)
        w.wait_for("全包", Access.BUTTON)
        until(lambda: focus(w) == [first] and inspect_selection(w, [first]) == {first: True},
              "Active search did not survive the tab switch")
        w.shot("04-return")
        w.button("清除搜索", Access.BUTTON)
        until(lambda: entries(w) == result["origin"], "Clearing lost the origin geometry")
        selection(w, report, no)
        w.shot("05-restored")
        # The directory itself is still Base; select relative scope explicitly
        # if the app has retained the most recent whole-archive preference.
        if any(n.role == Access.BUTTON and n.name == "全包" for n in w.ax.snapshot()):
            w.button("全包", Access.BUTTON)
        w.wait_for("目录及子目录", Access.BUTTON)
        search(w, "iNNeR/mAtCh.TXT")
        only(w, first)
        w.button("目录及子目录", Access.BUTTON)
        only(w, first, second)
        w.shot("06-global")
    require(hashes([a, b]) == before, "Search modified a ZIP")
    result.update(originals=before)


if __name__ == "__main__":
    raise SystemExit(main(dict(layout=layout, relative=relative)))
