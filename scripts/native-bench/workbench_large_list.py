"""Exercise 100,000 generated ZIP members inside a private qing-zip desktop.

Only local messages to this run's verified HWND. No clipboard, synthetic
modifier keys, global input, shell actions, archive edits or extractions.
"""
from __future__ import annotations

import win32con as wc

from browser import TREE_ITEM, entries, hashes, only, view
from browser_scale import characters, fixture
from creation_controls import read_prefs
from workbench import Access, launch, main, require, until
from workbench_focus import focus
from workbench_header import expect as header
from workbench_list_focus import inspect_selection

COUNT = 100_000
FIND = "搜索名称或路径"
CLEAR = "清除搜索"
CHECK = 50002
TXT_END, MD_END = 64, 2048


def nested(i):
    parent = "A/Batch-01" if i < COUNT // 2 else "B/Batch-02"
    return f"{parent}/照片-{i:05d}.txt"


def item(i):
    ext = "txt" if i < TXT_END else ("md" if i < MD_END else "log")
    return f"row-{i:05d}.{ext}"


def build(root, name, member):
    # 31033 is coprime to COUNT. Insertion order differs from display order.
    return fixture(root, name, (member((i * 31033) % COUNT) for i in range(COUNT)))


def unchanged(source, before, result):
    require(hashes([source]) == before, "Generated source changed")
    result.update(originals=before, files=COUNT)


def confirmed_search(w):
    until(lambda: [(i.role, i.name) for i in w.ax.snapshot() if i.focus]
          == [(Access.EDIT, FIND)], "Search editor does not own keyboard focus", 3)


def rows(w):
    return sorted(entries(w), key=lambda pair: pair[1][1])


def restored(w, origin, stem):
    # A screenshot is followed by a second full geometry comparison. A
    # transient match before a queued update finishes is not sufficient.
    w.absent(CLEAR)
    until(lambda: rows(w) == origin, "Clearing search lost its starting rows")
    w.shot(stem, .35)
    require(rows(w) == origin and not any(i.name == CLEAR for i in w.ax.snapshot()),
            "A stale result replaced the unfiltered listing")


def search(exe, root, out, result):
    source = build(root, "层级.zip", nested)
    before = hashes([source])
    with launch(exe, [source], root/"profile", out, result) as w:
        only(w, "A/", "B/")
        w.button("列表和视图设置", Access.BUTTON)
        flatten = w.ax.point("平铺子目录", Access.MENU)
        w.input.click(*flatten)
        w.input.key(wc.VK_F3)
        w.record["actions"].append(["flatten-and-focus", flatten, wc.VK_F3])
        confirmed_search(w)
        characters(w, "照片-67890")
        only(w, nested(67890))
        w.shot("01-flatten-search")
        w.button(CLEAR, Access.BUTTON)
        w.wait_for(nested(0), Access.ENTRY)
        first = rows(w)
        require([n for n, _ in first if n.endswith(".txt")][:3]
                == [nested(i) for i in range(3)], "Missing or unordered flattened files")
        require({n for n, _ in first if n.endswith("/")}
                == {"A/", "B/", "A/Batch-01/", "B/Batch-02/"}, "Missing flattened folders")
        w.shot("02-flat")
        w.wheel(24)
        w.absent(nested(0))
        w.shot("03-origin", .35)
        origin = rows(w)
        require(3 <= len(origin) < 100 and all(n.endswith(".txt") for n, _ in origin),
                "Unexpected flattened viewport")
        result.update(flat_start=first, scrolled_origin=origin)

        w.button(FIND, Access.EDIT)
        confirmed_search(w)
        characters(w, "照片-")
        w.wait_for(CLEAR, Access.BUTTON)
        confirmed_search(w)
        characters(w, "12345")
        w.input.key(wc.VK_ESCAPE)
        w.record["actions"].append(["clear-immediately", wc.VK_ESCAPE])
        restored(w, origin, "04-escape")

        w.button(FIND, Access.EDIT)
        confirmed_search(w)
        w.input.text("b/bATCH-02/")
        w.record["actions"].append(["path-prefix", "b/bATCH-02/"])
        confirmed_search(w)
        characters(w, "照片-67890")
        only(w, nested(67890))
        w.shot("05-path", .35)
        only(w, nested(67890))
        w.button(CLEAR, Access.BUTTON)
        restored(w, origin, "06-cleared")
        view(w, "平铺子目录")
        only(w, "A/", "B/")
        w.shot("07-return")
        only(w, "A/", "B/")
    unchanged(source, before, result)


def positioned(w, edge, height, stem):
    name = item(edge)
    until(lambda: focus(w) == [name], f"Expected the cursor on {name}")
    w.shot(stem)
    visible = rows(w)
    count = len(visible)
    require(3 <= count < 100, f"Unexpected number of exposed rows: {count}")
    start = 0 if edge == 0 else COUNT - count
    require([n for n, _ in visible] == [item(i) for i in range(start, start + count)],
            "Non-consecutive entries at an edge")
    top = [rect[1] for _, rect in visible]
    step = [b-a for a, b in zip(top, top[1:])]
    require(all(abs(d-height*w.input.scale) <= 2 for d in step), f"Wrong row spacing: {step}")
    check = {name: True, visible[1][0]: False}
    require(focus(w) == [name] and inspect_selection(w, check) == check,
            "Density or navigation displaced cursor or selection")
    w.ax.point(name, Access.ENTRY)  # Reject an off-client or clipped edge.
    w.record.setdefault("edges", []).append(dict(edge=edge, height=height, step=step,
                                                   visible=visible))
    return count


def change_density(w, profile, source, name, key):
    w.button("设置", Access.BUTTON)
    w.button(name, Access.BUTTON)
    until(lambda: read_prefs(profile).get("density") == key, "Density was not persisted")
    w.button(source.name, Access.TAB)
    w.wait_for("按名称排序", Access.BUTTON)
    until(lambda: w.wait_for(source.name, Access.TAB).focus, "Tab strip has no focus")
    w.key(wc.VK_ESCAPE)  # Return keyboard control from the tab strip to this list.


def density(exe, root, out, result):
    source = build(root, "间距.zip", item)
    before = hashes([source])
    profile = root/"profile"
    with launch(exe, [source], profile, out, result) as w:
        w.button(item(0), Access.ENTRY)
        first = positioned(w, 0, 38, "01-comfortable")
        w.key(wc.VK_END)
        last = positioned(w, COUNT - 1, 38, "02-end")
        change_density(w, profile, source, "紧凑", "compact")
        dense_last = positioned(w, COUNT - 1, 30, "03-compact-end")
        w.key(wc.VK_HOME)
        dense_first = positioned(w, 0, 30, "04-compact-home")
        change_density(w, profile, source, "舒适", "relaxed")
        restored_count = positioned(w, 0, 38, "05-restored")
        require(first == restored_count and dense_first > first and dense_last > last,
                "Changing density did not add rows or restore the layout")
    unchanged(source, before, result)


def choose(w, action):
    w.button("选中项的更多操作", Access.BUTTON)
    w.button("更多选择", Access.MENU)
    w.button(action, Access.MENU)


def totals(w, result, count, stem):
    header(w, 2, result)
    size = count * len(b"self-contained")  # Independent total for browser_scale.fixture.
    amount = f"{size} B" if size < 1024 else f"{size/1024:.1f} KB"
    if size >= 1024 * 1024:
        amount = f"{size/(1024 * 1024):.1f} MB"
    w.wait_for(f"已选 {count} 项，{amount}")
    w.button("选中项的更多操作", Access.BUTTON)
    w.button("属性", Access.MENU)
    w.wait_for("所选项目属性")
    w.wait_for(f"文件  {count} 个文件，0 个显式文件夹")
    w.wait_for(f"已知大小  {size} 字节")
    result.setdefault("totals", []).append(dict(count=count, size=size))
    w.shot(stem)
    w.key(wc.VK_ESCAPE)
    w.wait_for("选中项的更多操作", Access.BUTTON)


def expect(w, wanted):
    until(lambda: inspect_selection(w, wanted) == wanted, f"Unexpected selection: {wanted}")


def selection(exe, root, out, result):
    source = build(root, "选区.zip", item)
    before = hashes([source])
    with launch(exe, [source], root/"profile", out, result) as w:
        a, b = item(0), item(1)
        w.button(a, Access.ENTRY)
        expect(w, {a: True, b: False})
        choose(w, "按名称选择…")
        until(lambda: focus(w) == ["名称模式"], "Mask editor was not focused")
        w.button("应用", Access.BUTTON)  # Built-in *.txt selects the first 64 rows.
        w.wait_for(a, Access.ENTRY)
        expect(w, {a: True, b: True})
        totals(w, result, TXT_END, "01-mask")
        steps = 0
        for _ in range(14):
            steps += 12
            w.wheel(12)
            away = rows(w)
            if len(away) >= 4 and all(n.endswith(".md") for n, _ in away):
                break
        else:
            raise AssertionError("The original range never scrolled out of the UIA tree")
        w.shot("02-unloaded", .35)
        away = rows(w)
        require(len(away) >= 4 and all(n.endswith(".md") for n, _ in away)
                and not any(i.focus for i in w.ax.snapshot() if i.role == Access.ENTRY),
                "Unloaded range retained a visible focus or unexpected rows")
        middle = len(away) // 2
        c, d = away[middle][0], away[middle + 1][0]
        expect(w, {c: False, d: False})
        w.button("选择 " + c, CHECK)
        until(lambda: focus(w) == [c], "Checkbox did not move the cursor")
        expect(w, {c: True, d: False})
        totals(w, result, TXT_END + 1, "03-appended")
        choose(w, "选择同类型")
        expect(w, {c: True, d: True})
        totals(w, result, MD_END, "04-type")
        w.wheel(-steps - 12)
        w.wait_for(a, Access.ENTRY)
        expect(w, {a: True, b: True})
        w.button("选择 "+a, CHECK)
        until(lambda: focus(w) == [a], "Unchecked item lost keyboard focus")
        expect(w, {a: False, b: True})
        totals(w, result, MD_END - 1, "05-return")
        choose(w, "反选")
        expect(w, {a: True, b: False})
        totals(w, result, COUNT - MD_END + 1, "06-inverted")
        result.update(unloaded=away, appended=c)
    unchanged(source, before, result)


def change_folder_during_search(w, label, role, stem):
    """Narrow a known active search, immediately clicking a still visible target."""
    w.button(FIND, Access.EDIT)
    confirmed_search(w)
    point = w.ax.point(label, role)
    characters(w, "照片-1")
    w.wait_for(CLEAR, Access.BUTTON)
    first = nested(10000)
    w.wait_for(first, Access.ENTRY)
    # A selection on A must not transfer to rows in the destination folder.
    w.button(first, Access.ENTRY)
    expect(w, {first: True, nested(10001): False})
    w.button(FIND, Access.EDIT)
    confirmed_search(w)
    w.key(wc.VK_END)
    w.shot(stem)
    confirmed_search(w)
    require(w.ax.point(label, role) == point, f"Search moved the target: {label}")
    characters(w, "2345")
    w.input.click(*point)
    w.record["actions"].append(["narrow-and-switch", label, point])
    # This target is the breadcrumb or a tree node, never a search-result row.
    # Its position must not change with filtering. Do not retry the click.
    w.absent(CLEAR)
    if role == TREE_ITEM:
        after = w.ax.point(label, role)
        w.record.setdefault("tree_points", []).append(
            dict(label=label, before=point, after=after, scale=w.input.scale))
        require(after == point, "Tree node moved during the switch")


def switched_rows(w, result, stem):
    w.wait_for("Batch-02", Access.BUTTON)
    w.wait_for(nested(COUNT // 2), Access.ENTRY)
    header(w, 0, result)
    w.shot(stem, .35)
    visible = rows(w)
    require(3 <= len(visible) < 100 and [n for n, _ in visible]
            == [nested(COUNT // 2 + i) for i in range(len(visible))],
            "Stale results, wrong directory or wrong scroll offset")
    expect(w, {visible[0][0]: False, visible[1][0]: False})
    require(not any(i.name == CLEAR for i in w.ax.snapshot()) and rows(w) == visible,
            "Stale query reappeared after the folder switch")
    return visible


def switch_folder(exe, root, out, result):
    switching(exe, root, out, result, from_child=True)


def switch_tree(exe, root, out, result):
    switching(exe, root, out, result, from_child=False)


def switching(exe, root, out, result, *, from_child):
    source = build(root, "换目录.zip", nested)
    before = hashes([source])
    with launch(exe, [source], root/"profile", out, result) as w:
        only(w, "A/", "B/")
        start = rows(w)
        if from_child:
            w.button("Batch-01", TREE_ITEM)
            w.wait_for(nested(0), Access.ENTRY)
            # The two-level breadcrumb shows the archive's own caption. The icon-only
            # root at greater depth instead exposes a generic accessible label.
            change_folder_during_search(w, source.name, Access.BUTTON, "01-from-a")
            header(w, 0, result)
            restored(w, start, "02-root")
            expect(w, {"A/": False, "B/": False})
        change_folder_during_search(w, "Batch-02", TREE_ITEM, "03-from-root")
        target = switched_rows(w, result, "04-to-b")
        require(focus(w) == ["Batch-02"], "Tree focus did not reach the destination")
        w.button("后退", Access.BUTTON)
        restored(w, start, "05-back")
        w.button("前进", Access.BUTTON)
        require(switched_rows(w, result, "06-forward") == target,
                "History restored a different viewport")
        result.update(root_rows=start, switched=target)
    unchanged(source, before, result)


if __name__ == "__main__":
    cases = (search, density, selection, switch_folder, switch_tree)
    raise SystemExit(main({case.__name__: case for case in cases}))
