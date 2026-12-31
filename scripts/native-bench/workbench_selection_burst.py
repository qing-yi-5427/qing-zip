"""Consecutive pointer presses on one verified archive window.

Only synthetic plain ZIPs, with no global input, clipboard, shell drag or mutations.
Inputs within a group do not wait for a redraw or poll UIA between presses.
"""
from __future__ import annotations

import win32api
import win32con as wc
import win32gui

from browser import hashes, only, view, zip_file
from workbench import Access, launch, main, require, until
from workbench_focus import focus
from workbench_list_focus import inspect_selection

A, B, C = NAMES = ("first.txt", "second.txt", "third.txt")
CHECK = 50002


def expect(w, selected, current):
    expected = {name: name in selected for name in NAMES}
    until(lambda: focus(w) == [current] and inspect_selection(w, expected) == expected,
          f"Missed a press, expected focus on {current}, selection {expected}", 2)
    w.record.setdefault("confirmed", []).append(dict(selection=expected, focus=current))


def burst(w, *presses, context=None):
    # Resolve all positions from the last confirmed view before dispatch.
    points = [(name, *w.ax.point(name, role)) for name, role in presses]
    if context:
        x, y = w.ax.point(context, Access.ENTRY)
        x, y = round(x*w.input.scale), round(y*w.input.scale)
        _, _, width, height = win32gui.GetClientRect(w.hwnd)
        require(0 <= x < width and 0 <= y < height, "Context point outside client")
        point = win32api.MAKELONG(x, y)
    stamps = [w.input.click(x, y) for _, x, y in points]
    if context:
        w.app.check(w.hwnd)
        win32gui.PostMessage(w.hwnd, wc.WM_RBUTTONDOWN, wc.MK_RBUTTON, point)
        win32gui.PostMessage(w.hwnd, wc.WM_RBUTTONUP, 0, point)
    # Dispatch spacing is diagnostic only. It does not measure app latency.
    w.record["actions"].append(["burst", points, context,
                                [round((s-stamps[0])*1000, 3) for s in stamps]])


def run(exe, root, out, result, tiles):
    sample = zip_file(root, "presses.zip", {name: name.encode() for name in NAMES})
    before = hashes([sample])
    with launch(exe, [sample], root/"profile", out, result) as w:
        only(w, *NAMES)
        if tiles:
            view(w, "大图标")
            w.wait_for("缩小图标", Access.BUTTON)
            only(w, *NAMES)
        w.shot("00-start")
        row_a, row_c = (A, Access.ENTRY), (C, Access.ENTRY)
        a, b, c = [("选择 "+name, CHECK) for name in NAMES]
        burst(w, row_a, b)
        expect(w, (A, B), B)
        w.shot("01-add")
        burst(w, a, a)
        # The selection is unchanged, but focus must have moved even if both
        # clicks hit the same checkbox before the next paint.
        expect(w, (A, B), A)
        w.shot("02-retoggle")
        # Assert again after the capture so a transient matching snapshot
        # cannot mask a missing second toggle.
        require(inspect_selection(w, NAMES) == {A: True, B: True, C: False},
                "Repeated checkbox left the wrong selection")
        burst(w, c, b, context=C)
        w.wait_for("更多选择", Access.MENU)
        require(not any(item.name == "预览" and item.role == Access.MENU
                        for item in w.ax.snapshot()), "Single-item menu after multi-select")
        w.shot("03-menu")
        w.key(wc.VK_ESCAPE)
        w.absent("更多选择")
        expect(w, (A, C), C)
        burst(w, row_c, row_a)
        expect(w, (A,), A)
        w.shot("04-single")
    require(hashes([sample]) == before, "Pointer actions modified the ZIP")
    result.update(originals=before)


def header(exe, root, out, result):
    from workbench_header import expect as expect_header

    sample = zip_file(root, "header.zip", {name: name.encode() for name in NAMES})
    before = hashes([sample])
    with launch(exe, [sample], root/"profile", out, result) as w:
        only(w, *NAMES)
        w.button(A, Access.ENTRY)
        expect(w, (A,), A)
        expect_header(w, 2, result)
        w.shot("00-mixed")
        toggle = ("全选", CHECK)
        a = ("选择 "+A, CHECK)
        burst(w, toggle, toggle)
        expect_header(w, 0, result)
        require(inspect_selection(w, NAMES) == dict.fromkeys(NAMES, False),
                "Repeated header click did not clear the selection")
        w.shot("01-cleared")
        burst(w, toggle, a)
        expect(w, (B, C), A)
        expect_header(w, 2, result)
        w.shot("02-minus-first")
        burst(w, a, toggle)
        expect_header(w, 0, result)
        require(inspect_selection(w, NAMES) == dict.fromkeys(NAMES, False),
                "Header did not use the most recent selection")
        w.shot("03-cleared")
    require(hashes([sample]) == before, "Header actions modified the ZIP")
    result.update(originals=before)


def details(exe, root, out, result):
    run(exe, root, out, result, False)


def tiles(exe, root, out, result):
    run(exe, root, out, result, True)


def toolbar(exe, root, out, result):
    sample = zip_file(root, "commands.zip", {name: name.encode() for name in NAMES})
    before = hashes([sample])
    with launch(exe, [sample], root / "profile", out, result) as w:
        only(w, *NAMES)
        w.button(A, Access.ENTRY)
        expect(w, (A,), A)
        w.shot("00-single")
        menu = ("选中项的更多操作", Access.BUTTON)
        for index, active in enumerate([(A, B), (A,)], 1):
            burst(w, ("选择 " + B, CHECK), menu)
            w.wait_for("更多选择", Access.MENU)
            verbs = {i.name for i in w.ax.snapshot() if i.role == Access.MENU}
            require("复制完整路径" in verbs and ("预览" in verbs) == (len(active) == 1),
                    f"Stale menu for {active}: {verbs}")
            w.shot(f"0{index}-commands")
            w.key(wc.VK_ESCAPE)
            w.absent("更多选择")
            expect(w, active, B)
        burst(w, ("选择 " + A, CHECK), menu)
        w.absent(menu[0])
        w.shot("03-cleared")
        require(not any(i.role == Access.MENU for i in w.ax.snapshot()),
                "A stale press opened a menu for no selection")
        require(inspect_selection(w, NAMES) == dict.fromkeys(NAMES, False),
                "Menu press changed the cleared selection")
    require(hashes([sample]) == before, "Menu actions modified the ZIP")
    result.update(originals=before)


def totals(exe, root, out, result):
    sample = zip_file(root, "selection.zip",
                      {"pack/a.txt": b"a"*128, "pack/b.txt": b"b"*384, "root.txt": b"r"*512})
    before = hashes([sample])
    with launch(exe, [sample], root/"profile", out, result) as w:
        only(w, "pack/", "root.txt")
        w.button("pack/", Access.ENTRY)
        w.wait_for("已选 1 项，2 个文件  ·  512 B")
        w.shot("01-folder")
        w.button("root.txt", Access.ENTRY)
        w.wait_for("已选 1 项，512 B")
        view(w, "平铺子目录")
        w.wait_for("pack/a.txt", Access.ENTRY)
        w.button("pack/", Access.ENTRY)
        w.button("选择 pack/a.txt", CHECK)
        w.wait_for("已选 2 项，2 个文件  ·  512 B")
        w.shot("02-overlap")
        w.button("全选", CHECK)
        w.wait_for("已选 4 项，3 个文件  ·  1.0 KB")
        w.shot("03-all")
        burst(w, ("pack/", Access.ENTRY), ("pack/b.txt", Access.ENTRY))
        w.wait_for("已选 1 项，384 B")
        w.shot("04-single")
        w.absent("已选 1 项，2 个文件  ·  512 B")
        w.absent("已选 4 项，3 个文件  ·  1.0 KB")
        w.wait_for("已选 1 项，384 B")
    require(hashes([sample]) == before, "Summarizing changed an input")
    result.update(originals=before, no_overlap=True, one_file_after_burst=True)


def check_range(exe, root, out, result, icons):
    sample = zip_file(root, "checks.zip", {name: name.encode() for name in NAMES})
    before = hashes([sample])
    with launch(exe, [sample], root/"profile", out, result) as w:
        only(w, *NAMES)
        if icons:
            view(w, "大图标")
            w.wait_for("缩小图标", Access.BUTTON)
            only(w, *NAMES)

        def post(name, msg):
            w.app.check(w.hwnd)
            x, y = w.ax.point("选择 " + name, CHECK)
            x, y = round(x*w.input.scale), round(y*w.input.scale)
            _, _, width, height = win32gui.GetClientRect(w.hwnd)
            require(0 <= x < width and 0 <= y < height, "Checkbox outside window")
            flags = 0 if msg == wc.WM_LBUTTONUP else wc.MK_LBUTTON
            win32gui.PostMessage(w.hwnd, msg, flags, win32api.MAKELONG(x, y))
            w.record["actions"].append(["range", name, msg, x, y])

        w.button(B, Access.ENTRY)
        expect(w, (B,), B)
        w.shot("01-initial")
        post(A, wc.WM_LBUTTONDOWN)
        expect(w, (A, B), A)
        post(C, wc.WM_MOUSEMOVE)
        expect(w, NAMES, C)
        w.shot("02-checked")
        post(A, wc.WM_MOUSEMOVE)
        expect(w, (A, B), A)
        post(A, wc.WM_LBUTTONUP)
        w.shot("03-shortened")
        post(B, wc.WM_LBUTTONDOWN)
        expect(w, (A,), B)
        post(A, wc.WM_MOUSEMOVE)
        expect(w, (), A)
        w.shot("04-unchecked")
        post(C, wc.WM_MOUSEMOVE)
        expect(w, (A,), C)
        w.key(wc.VK_ESCAPE)
        post(C, wc.WM_LBUTTONUP)
        expect(w, (A, B), A)
        w.shot("05-restored")
        w.absent("隔离测试不向其他应用拖出文件。")
    require(hashes([sample]) == before, "Checkbox drag changed original data")
    result.update(originals=before, reversed=True, escaped=True)


def check_rows(exe, root, out, result):
    check_range(exe, root, out, result, False)


def check_tiles(exe, root, out, result):
    check_range(exe, root, out, result, True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (details, tiles, header, toolbar, totals, check_rows, check_tiles)}))
