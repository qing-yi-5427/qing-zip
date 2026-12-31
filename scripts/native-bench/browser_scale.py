"""Large archive views on an owned Win32 desktop, using only generated ZIPs.

This checks real controls, viewport geometry and file preservation. Posted
characters exercise the search path, not an IME or a physical keyboard.
"""
from __future__ import annotations

import zipfile

import win32con as wc
import win32gui

from browser import TREE_ITEM, entries, hashes, only, title, view, zip_file
from workbench import Access, cached_observation, launch, main, require, until


def fixture(root, name, paths):
    target = root / name
    with zipfile.ZipFile(target, "x") as archive:
        for path in paths:
            item = zipfile.ZipInfo(path, date_time=(2025, 8, 18, 9, 30, 0))
            archive.writestr(item, b"self-contained")
    return target


def tree_rows(w):
    return sorted((i.name, i.rect) for i in w.ax.snapshot() if i.role == TREE_ITEM)


@cached_observation
def tree_info(w, name, position, description):
    """Read only the visible tree of this run's verified private HWND."""
    until(lambda: w.wait_for(name, TREE_ITEM).focus, f"Tree focus did not follow {name}")
    ax = w.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    query = ax.client.CreateCacheRequest()
    # Older automation type libraries can omit these documented IDs.
    props = (getattr(api, "UIA_PositionInSetPropertyId", 30152),
             getattr(api, "UIA_FullDescriptionPropertyId", 30159))
    for prop in (api.UIA_ProcessIdPropertyId, api.UIA_ControlTypePropertyId,
                 api.UIA_NamePropertyId, api.UIA_HasKeyboardFocusPropertyId, *props):
        query.AddProperty(prop)
    rows = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    for index in range(rows.Length):
        item = rows.GetElement(index)
        if (item.CachedProcessId != ax.app.pid or item.CachedControlType != TREE_ITEM
                or item.CachedName != name):
            continue
        actual = [item.GetCachedPropertyValue(prop) for prop in props]
        w.record.setdefault("tree_metadata", []).append(
            dict(name=name, position=actual[0], description=actual[1],
                 focus=bool(item.CachedHasKeyboardFocus)))
        require(actual == [position, description], f"Wrong tree metadata {name}: {actual}")
        require(item.CachedHasKeyboardFocus, f"Keyboard focus did not follow {name}")
        return
    raise AssertionError(f"Visible tree row missing: {name}")


def visible_order(w, prefix):
    rows = sorted(entries(w), key=lambda item: (item[1][1], item[1][0]))
    return [name for name, _ in rows[:len(prefix)]] == prefix


def tree(exe, root, out, result):
    folders = 50_000
    source = fixture(root, "目录树.zip",
                     (f"A{i:05}/B{i:05}/note.txt" for i in range(folders)))
    other = zip_file(root, "other.zip", {"other.txt": b"other"})
    paths = [source, other]
    before = hashes(paths)
    with launch(exe, paths, root / "profile", out, result) as w:
        w.wait_for(other.name, Access.TAB)
        w.button(source.name, Access.TAB)
        title(w, source.name)
        w.wait_for("A00000/", Access.ENTRY)
        w.button(source.name, TREE_ITEM)
        w.wait_for("B00000", TREE_ITEM)
        tree_info(w, source.name, 1, "第 1 级，同级第 1 项，共 1 项，已展开")
        origin = entries(w)
        start = tree_rows(w)
        result.update(initial_tree=start, initial_list=origin)
        require(3 <= len(start) < 100 and 3 <= len(origin) < 100,
                "Unexpected exposed row count in the large archive")
        w.button("折叠 A00000", Access.BUTTON)
        w.absent("B00000")
        tree_info(w, "A00000", 1, "第 2 级，同级第 1 项，共 50000 项，已折叠")
        require(entries(w) == origin, "Clicking the chevron opened the folder")
        w.button("展开 A00000", Access.BUTTON)
        w.wait_for("B00000", TREE_ITEM)
        tree_info(w, "A00000", 1, "第 2 级，同级第 1 项，共 50000 项，已展开")
        w.shot("01-root")
        w.key(wc.VK_END)
        w.wait_for("B49999", TREE_ITEM)
        require(entries(w) == origin, "Tree focus changed the directory listing")
        end = tree_rows(w)
        tree_info(w, "B49999", 1, "第 3 级，同级第 1 项，共 1 项")
        w.shot("02-end")
        w.key(wc.VK_LEFT)
        w.key(wc.VK_LEFT)
        until(lambda: all(name != "B49999" for name, _ in tree_rows(w)),
              "Last branch did not collapse")
        w.wait_for("A49999", TREE_ITEM)
        collapsed = tree_rows(w)
        tree_info(w, "A49999", 50000, "第 2 级，同级第 50000 项，共 50000 项，已折叠")
        require(entries(w) == origin, "Folding changed the directory")
        w.shot("03-collapsed")
        w.button(other.name, Access.TAB)
        only(w, "other.txt")
        w.button(source.name, Access.TAB)
        title(w, source.name)
        until(lambda: tree_rows(w) == collapsed and entries(w) == origin,
              "Tab switch lost tree offset, branch state or list geometry")
        w.shot("04-back")
        w.key(wc.VK_RETURN)  # Tab strip to previous control.
        w.key(wc.VK_RETURN)  # Commit the parent directory.
        only(w, "A49999/B49999/")
        w.key(wc.VK_RIGHT)
        w.key(wc.VK_RIGHT)
        w.key(wc.VK_RETURN)
        only(w, "A49999/B49999/note.txt")
        w.shot("05-last-child")
        w.key(wc.VK_HOME)
        w.wait_for(source.name, TREE_ITEM)
        w.key(wc.VK_LEFT)
        until(lambda: [name for name, _ in tree_rows(w)] == [source.name],
              "Root collapse left descendants exposed")
        only(w, "A49999/B49999/note.txt")
        w.shot("06-root-fold")
        w.key(wc.VK_RIGHT)
        w.wait_for("B00000", TREE_ITEM)
        w.key(wc.VK_END)
        w.wait_for("B49999", TREE_ITEM)
        w.key(wc.VK_HOME)
        w.key(wc.VK_RETURN)
        try:
            until(lambda: entries(w) == origin and tree_rows(w) == start,
                  "Root did not restore both original viewports")
        except TimeoutError:
            result.update(last_tree=tree_rows(w), last_list=entries(w))
            raise
        w.shot("07-root-return")
    require(hashes(paths) == before, "Navigation modified a generated source archive")
    result.update(originals=before, files=folders, folders=folders * 2, top=start,
                  end=end, collapsed=collapsed, root_list=origin)


def characters(w, query):
    require(all(c in "照片-0123456789" for c in query), "Unexpected test input")
    until(lambda: w.wait_for("搜索名称或路径", Access.EDIT).focus, "Search field not focused")
    w.app.check(w.hwnd)
    for c in query:
        win32gui.PostMessage(w.hwnd, wc.WM_CHAR, ord(c), 1)
    w.record["actions"].append(["WM_CHAR", query])


def query(exe, root, out, result):
    count = 100_000
    source = fixture(root, "照片集.zip",
                     (f"照片-{i * 31033 % count:05}.txt" for i in range(count)))
    other = zip_file(root, "other.zip", {"other.txt": b"other"})
    paths = [source, other]
    before = hashes(paths)
    with launch(exe, paths, root / "profile", out, result) as w:
        w.wait_for(other.name, Access.TAB)
        w.button(source.name, Access.TAB)
        title(w, source.name)
        first = [f"照片-{i:05}.txt" for i in range(5)]
        last = [f"照片-{99999 - i:05}.txt" for i in range(5)]
        until(lambda: visible_order(w, first), "Initial Chinese ordering")
        origin = entries(w)
        w.shot("01-start")
        w.button("搜索名称或路径", Access.EDIT)
        characters(w, "1")
        ascending = [f"照片-{i:05}.txt" for i in [1, 10, 11, 12, 13]]
        descending = [f"照片-{i:05}.txt" for i in [99991, 99981, 99971, 99961, 99951]]
        until(lambda: visible_order(w, ascending), "Partial result sequence")
        w.shot("02-partial")
        w.button("按名称排序", Access.BUTTON)
        until(lambda: visible_order(w, descending), "Partial results did not reverse")
        w.shot("03-reversed")
        w.button("清除搜索", Access.BUTTON)
        until(lambda: visible_order(w, last), "Cleared search lost the new descending sort")
        w.button("搜索名称或路径", Access.EDIT)
        characters(w, "照片")
        w.wait_for("清除搜索", Access.BUTTON)
        until(lambda: visible_order(w, last), "Broad Chinese search lost the sort")
        w.shot("04-all")
        w.button("按名称排序", Access.BUTTON)
        until(lambda: visible_order(w, first), "Broad search did not reverse")
        w.button("清除搜索", Access.BUTTON)
        until(lambda: entries(w) == origin, "Broad search did not restore the original viewport")
        w.button("搜索名称或路径", Access.EDIT)
        x, y = w.ax.point(other.name, Access.TAB)
        characters(w, "照片-67890")
        w.input.click(x, y)
        w.record["actions"].append([other.name, x, y])
        title(w, other.name)
        only(w, "other.txt")
        w.shot("05-switched")
        w.button(source.name, Access.TAB)
        only(w, "照片-67890.txt")
        w.shot("06-latest")
        w.button("清除搜索", Access.BUTTON)
        until(lambda: entries(w) == origin, "Rapid search lost its origin")
        w.button("照片-00000.txt", Access.ENTRY)
        w.key(wc.VK_END)
        w.wait_for(last[0], Access.ENTRY)
        w.button("按名称排序", Access.BUTTON)
        until(lambda: visible_order(w, last), "Reordered cursor did not move to the top")
        until(lambda: w.wait_for(last[0], Access.ENTRY).focus, "Sort lost the row cursor")
        w.shot("07-focused")
        view(w, "大图标")
        w.wait_for(last[0], Access.ENTRY)
        w.button(other.name, Access.TAB)
        only(w, "other.txt")
        w.button(source.name, Access.TAB)
        w.key(wc.VK_RETURN)
        w.wait_for("缩小图标", Access.BUTTON)
        until(lambda: w.wait_for(last[0], Access.ENTRY).focus, "Tab switch lost the icon cursor")
        w.shot("08-icons")
    require(hashes(paths) == before, "Search modified a generated archive")
    result.update(originals=before, files=count, initial=origin)


if __name__ == "__main__":
    raise SystemExit(main({f.__name__: f for f in (tree, query)}))
