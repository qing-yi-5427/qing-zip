"""Isolated GPUI archive browser checks. Use only a trusted local native build.

All operations stay inside the owned private desktop and disposable case root.
No system clipboard, external editors, shell exports, recycle or file replacements.
"""
from __future__ import annotations

import hashlib
import time
import zipfile

import win32api
import win32con as wc
import win32gui

from workbench import Access, Window, archive, launch, main, require, until


def zip_file(root, name, contents):
    source = root / name
    with source.open("xb") as file:
        file.write(archive(contents))
    return source


def hashes(paths):
    return {file.name: hashlib.sha256(file.read_bytes()).hexdigest() for file in paths}


def click_key(w: Window, vk, held=False):
    if not held:
        w.key(vk)
        return
    w.app.check(w.hwnd)
    data = 1 | (win32api.MapVirtualKey(vk, 0) << 16) | (1 << 30)
    win32gui.PostMessage(w.hwnd, wc.WM_KEYDOWN, vk, data)
    win32gui.PostMessage(w.hwnd, wc.WM_KEYUP, vk, data | (1 << 31))
    w.record["actions"].append(["held", vk])
    time.sleep(.12)


def title(w, filename):
    until(lambda: win32gui.GetWindowText(w.hwnd) == f"{filename} — qing-zip",
          f"Expected selected archive {filename}")


def screenshot_hash(w):
    return w.record["captures"][-1]["sha256"]


def focus_search(w):
    label = "搜索名称或路径"
    w.button(label, Access.EDIT)
    until(lambda: any(i.role == Access.EDIT and i.name == label and i.focus
                      for i in w.ax.snapshot()), "Search field did not acquire focus")


def tabs(exe, root, out, result):
    paths = [zip_file(root, n, {
        "A/target.txt": ("apple " + n).encode(),
        "B/target.txt": ("berry " + n).encode(),
        "origin.txt": b"independent root file",
    }) for n in ("alpha.zip", "beta.zip", "gamma.zip")]
    before = hashes(paths)
    with launch(exe, paths, root / "profile", out, result) as w:
        w.wait_for("gamma.zip", Access.TAB)
        w.wait_for("origin.txt", Access.ENTRY)
        w.shot("00-host")
        w.button("alpha.zip", Access.TAB)
        title(w, "alpha.zip")
        w.shot("01-alpha")
        for key, filename, label in [
            (wc.VK_LEFT, "gamma.zip", "02-wrap-left"),
            (wc.VK_RIGHT, "alpha.zip", "03-wrap-right"),
            (wc.VK_END, "gamma.zip", "04-end"),
            (wc.VK_HOME, "alpha.zip", "05-home"),
        ]:
            w.key(key)
            title(w, filename)
            w.shot(label)
        w.key(wc.VK_RETURN)
        focus_search(w)
        w.input.text("target.txt")
        w.wait_for("A/target.txt", Access.ENTRY)
        w.wait_for("B/target.txt", Access.ENTRY)
        w.key(wc.VK_DOWN)
        w.shot("06-search-cursor")
        first = screenshot_hash(w)
        click_key(w, wc.VK_RETURN, held=True)
        w.shot("07-held")
        require(first == screenshot_hash(w), "Repeated Enter changed the workbench")
        w.key(wc.VK_APPS)
        w.wait_for("定位到所在目录", Access.MENU)
        w.shot("08-context-menu")
        w.key(wc.VK_ESCAPE)
        w.key(wc.VK_END)
        w.shot("09-second")
        focus_search(w)
        w.key(wc.VK_RETURN)
        w.shot("10-first-cursor")
        selection = screenshot_hash(w)
        w.key(wc.VK_SPACE)
        w.wait_for("复制文本", Access.BUTTON)
        w.shot("11-first-preview", .4)
        w.key(wc.VK_ESCAPE)
        w.wait_for("B/target.txt", Access.ENTRY)
        w.shot("12-selection-retained")
        require(selection == screenshot_hash(w), "Preview changed the selection or focus")
        w.key(wc.VK_ESCAPE)
        w.wait_for("origin.txt", Access.ENTRY)
        w.shot("13-home")
        w.button("beta.zip", Access.TAB)
        title(w, "beta.zip")
        w.key(wc.VK_DELETE)
        title(w, "gamma.zip")
        w.absent("beta.zip")
        w.shot("14-delete-tab")
        w.button("alpha.zip", Access.TAB)
        w.key(wc.VK_RETURN)
        w.key(wc.VK_END)
        w.shot("15-origin")
        selection = screenshot_hash(w)
        w.key(wc.VK_RETURN)
        w.wait_for("复制文本", Access.BUTTON)
        w.shot("16-opened", .4)
        w.key(wc.VK_ESCAPE)
        w.shot("17-restored")
        require(selection == screenshot_hash(w), "Enter changed the selection or focus")
    require(hashes(paths) == before, "Tab or preview operation changed an original archive")
    result.update(originals=before, expected_first_preview="apple alpha.zip")


def drag(w: Window, start, end):
    """Coordinates are physical client pixels of one verified HWND."""
    _, _, width, height = win32gui.GetClientRect(w.hwnd)

    def post(msg, p, buttons):
        w.app.check(w.hwnd)
        x, y = map(round, p)
        require(0 <= x < width and 0 <= y < height, "Drag point outside owned window")
        win32gui.PostMessage(w.hwnd, msg, buttons, win32api.MAKELONG(x, y))

    post(wc.WM_MOUSEMOVE, start, 0)
    post(wc.WM_LBUTTONDOWN, start, wc.MK_LBUTTON)
    time.sleep(.08)
    for n in range(1, 11):
        pos = tuple(a + (b - a) * n / 10 for a, b in zip(start, end))
        post(wc.WM_MOUSEMOVE, pos, wc.MK_LBUTTON)
        time.sleep(.025)
    post(wc.WM_LBUTTONUP, end, 0)
    w.record["actions"].append(["drag", start, end])
    time.sleep(.18)


def view(w, label):
    w.button("列表和视图设置", Access.BUTTON)
    w.button(label, Access.MENU)


def configure(w, action):
    view(w, "选择列与宽度…")
    w.button(action, Access.BUTTON)
    w.shot("settings-" + action)
    w.button("应用", Access.BUTTON)
    w.wait_for("按名称排序", Access.BUTTON)


def columns(exe, root, out, result):
    items = {f"项目-{i:03d}.txt": f"content {i}".encode() for i in range(60)}
    sample = zip_file(root, "列布局.zip", items)
    before = hashes([sample])
    with launch(exe, [sample], root / "profile", out, result) as w:
        w.wait_for("项目-000.txt", Access.ENTRY)
        scale = w.input.scale
        name = "按名称排序"
        old = w.wait_for(name, Access.BUTTON).rect
        w.shot("00-default")
        x, y = old[2] - 4 * scale, (old[1] + old[3]) / 2
        drag(w, (x, y), (x - 70 * scale, y))
        new = w.wait_for(name, Access.BUTTON).rect
        w.shot("01-resized")
        require(abs(old[2] - new[2] - 70 * scale) < 3, f"Name column drag was not applied: {old} -> {new}")
        configure(w, "显示全部")
        w.shot("02-manual")
        fixed = w.wait_for(name, Access.BUTTON).rect
        require(fixed == new, "Showing all columns changed the name width")
        _, _, width, height = win32gui.GetClientRect(w.hwnd)
        bar_y = height - 41 * scale
        drag(w, (fixed[2] + 25 * scale, bar_y), (width - 16 * scale, bar_y))
        w.shot("03-horizontal-end")
        last = w.wait_for("按注释排序", Access.BUTTON).rect
        require(last[2] <= width and fixed[2] <= last[0], f"Last column inaccessible: {last}")
        require(w.wait_for(name, Access.BUTTON).rect == fixed, "Leading name column moved")
        w.button("按注释排序", Access.BUTTON)
        w.shot("04-sorted-hidden-column")
        configure(w, "恢复默认")
        w.shot("05-reset")
        w.absent("按注释排序")
        require(w.wait_for(name, Access.BUTTON).rect == old, "Reset did not restore fitted width")
        w.input.resize(round(780 * scale), round(525 * scale))
        w.wait_for("按大小排序", Access.BUTTON)
        w.shot("06-fit")
        result.update(before_name=old, manual_name=new, last_column=last)
    require(hashes([sample]) == before, "Column operations changed the source archive")
    result.update(originals=before)


TREE_ITEM = 50024


def entries(w):
    return sorted((i.name, i.rect) for i in w.ax.snapshot() if i.role == Access.ENTRY)


def only(w, *names):
    expected = sorted(names)
    until(lambda: [name for name, _ in entries(w)] == expected, f"Expected visible members {names}")


def tree(exe, root, out, result):
    sample = zip_file(root, "tree.zip", {
        "A/branch/target.txt": b"one", "A/empty/": b"",
        "B/nested/target.txt": b"second", "root.txt": b"root",
    })
    before = hashes([sample])
    with launch(exe, [sample], root / "profile", out, result) as w:
        w.wait_for("A", TREE_ITEM)
        only(w, "A/", "B/", "root.txt")
        w.shot("00-root")
        w.button("A", TREE_ITEM)
        only(w, "A/branch/", "A/empty/")
        w.key(wc.VK_LEFT)
        w.absent("branch")
        w.wait_for("nested", TREE_ITEM)
        only(w, "A/branch/", "A/empty/")
        w.shot("01-collapse")
        w.key(wc.VK_RIGHT)
        w.wait_for("branch", TREE_ITEM)
        w.key(wc.VK_RIGHT)
        w.key(wc.VK_RETURN)
        only(w, "A/branch/target.txt")
        w.shot("02-child")
        w.key(wc.VK_BACK)
        only(w, "A/branch/", "A/empty/")
        focus_search(w)
        w.input.text("TARGET.txt")
        only(w, "A/branch/target.txt")
        w.shot("03-relative")
        w.button("目录及子目录", Access.BUTTON)
        only(w, "A/branch/target.txt", "B/nested/target.txt")
        w.shot("04-archive")
        w.button("B/nested/target.txt", Access.ENTRY)
        w.button("选中项的更多操作", Access.BUTTON)
        w.button("定位到所在目录", Access.MENU)
        only(w, "B/nested/target.txt")
        w.absent("清除搜索")
        w.wait_for("nested", Access.BUTTON)
        w.shot("05-located")
        w.button("后退", Access.BUTTON)
        only(w, "A/branch/", "A/empty/")
        w.button("前进", Access.BUTTON)
        only(w, "B/nested/target.txt")
        w.button("empty", TREE_ITEM)
        only(w)
        w.shot("06-empty")
        w.button("tree.zip", TREE_ITEM)
        only(w, "A/", "B/", "root.txt")
        view(w, "平铺子目录")
        w.wait_for("A/branch/target.txt", Access.ENTRY)
        w.wait_for("B/nested/target.txt", Access.ENTRY)
        w.shot("07-flat")
        view(w, "大图标")
        w.wait_for("A/branch/target.txt", Access.ENTRY)
        w.wait_for("B/nested/target.txt", Access.ENTRY)
        w.shot("07-flat-icons")
        view(w, "详细信息")
        view(w, "平铺子目录")
        only(w, "A/", "B/", "root.txt")
        w.shot("08-restored")
    require(hashes([sample]) == before, "Tree navigation changed the source archive")
    result.update(originals=before)


def viewport(exe, root, out, result):
    from browser_grid import check_grid
    from benchmark import fixture, MARKER

    large = fixture(root, "large")
    small = zip_file(root, "other.zip", {"other.txt": b"other"})
    paths = [large, small]
    before = hashes(paths)
    last = "B099999-项目记录.txt"
    with launch(exe, paths, root / "profile", out, result) as w:
        w.wait_for(small.name, Access.TAB)
        w.button(large.name, Access.TAB)
        title(w, large.name)
        w.wait_for(MARKER, Access.ENTRY)
        w.key(wc.VK_RETURN)
        w.key(wc.VK_HOME)
        w.wheel(16)
        w.shot("00-scroll", .35)
        origin = entries(w)
        require(len(origin) > 3 and all(n != MARKER for n, _ in origin), "100k list did not scroll")
        result.update(origin=origin)
        focus_search(w)
        w.input.text("b099991")
        w.button(small.name, Access.TAB)
        only(w, "other.txt")
        w.button(large.name, Access.TAB)
        only(w, "B099991-项目记录.txt")
        w.shot("01-return")
        w.button("清除搜索", Access.BUTTON)
        until(lambda: entries(w) == origin, "Search origin geometry not restored")
        w.shot("02-origin")
        w.key(wc.VK_END)
        w.wait_for(last, Access.ENTRY)
        w.shot("03-end")
        w.key(wc.VK_PRIOR)
        w.shot("03-page-up")
        cursor, = [i.name for i in w.ax.snapshot() if i.focus and i.role == Access.ENTRY]
        jump = 99999 - int(cursor[1:7])
        require(3 <= jump <= len(entries(w)), f"Page Up moved by {jump} rows")
        result.update(page_rows=jump)
        w.key(wc.VK_NEXT)
        until(lambda: w.ax.find(last, Access.ENTRY, timeout=.3).focus, "Page Down missed last member")
        view(w, "大图标")
        w.wait_for(last, Access.ENTRY)
        w.shot("04-icons")
        check_grid(w, last)
        scale = w.input.scale
        w.input.resize(round(780 * scale), round(525 * scale))
        w.shot("05-narrow", .4)
        check_grid(w, last)
        w.wait_for(last, Access.ENTRY)
        lo = w.wait_for("缩小图标", Access.BUTTON).rect
        hi = w.wait_for("放大图标", Access.BUTTON).rect
        y = (lo[1] + lo[3]) / 2
        start, end = (lo[2] + 6 * scale, y), (hi[0] - 6 * scale, y)
        for a, b, size in [(start, end, 256), (end, start, 80)]:
            drag(w, a, b)
            w.wait_for(f"图标大小 {size} 像素")
            w.shot(f"05-zoom-{size}")
            check_grid(w, last)
            require(w.wait_for(last, Access.ENTRY).focus, f"Lost focus after zoom to {size}")
        view(w, "排序方式")
        w.button("改为降序", Access.MENU)
        until(lambda: w.wait_for(last, Access.ENTRY).rect[1] < round(190 * scale),
              "Descending order did not reveal selected item at the beginning")
        w.shot("05-reversed")
        check_grid(w, last, descending=True)
        view(w, "排序方式")
        w.button("改为升序", Access.MENU)
        until(lambda: w.wait_for(last, Access.ENTRY).rect[1] > round(230 * scale),
              "Ascending order did not reveal selected item at the end")
        for index, action in enumerate(["放大图标", "缩小图标", "详细信息"], 6):
            view(w, action)
            w.shot(f"{index:02d}-{action}")
            if index < 8:
                check_grid(w, last)
            require(w.wait_for(last, Access.ENTRY).focus, f"Lost focus after {action}")
        w.key(wc.VK_HOME)
        w.wait_for(MARKER, Access.ENTRY)
        w.shot("09-first")
    require(hashes(paths) == before, "Large list navigation changed original archives")
    result.update(originals=before)


def selection(exe, root, out, result):
    from workbench_list_focus import inspect_selection

    sample = zip_file(root, "selected.zip", {"first.txt": b"aa", "second.txt": b"abc", "more.md": b"ok"})
    before = hashes([sample])
    with launch(exe, [sample], root / "profile", out, result) as w:
        w.button("first.txt", Access.ENTRY)
        expected = {"first.txt": True, "second.txt": False, "more.md": False}
        until(lambda: inspect_selection(w, expected) == expected, "Single selection missing", 3)
        x, y = w.ax.point("second.txt", Access.ENTRY)
        left = w.wait_for("second.txt", Access.ENTRY).rect[0] / w.input.scale
        w.input.click(left + 19, y)
        expected["second.txt"] = True
        until(lambda: inspect_selection(w, expected) == expected, "Second checkbox missed", 3)
        w.shot("00-toggle")
        w.app.check(w.hwnd)
        point = win32api.MAKELONG(round(x * w.input.scale), round(y * w.input.scale))
        win32gui.PostMessage(w.hwnd, wc.WM_RBUTTONDOWN, wc.MK_RBUTTON, point)
        win32gui.PostMessage(w.hwnd, wc.WM_RBUTTONUP, 0, point)
        w.wait_for("更多选择", Access.MENU)
        require(not any(i.name == "预览" for i in w.ax.snapshot() if i.role == Access.MENU),
                "Right-click on a selected item dropped the other selection")
        w.shot("01-context")
        w.button("属性", Access.MENU)
        w.wait_for("已知大小  5 字节")
        w.shot("02-multiple")
        w.key(wc.VK_ESCAPE)
        w.button("选中项的更多操作", Access.BUTTON)
        w.button("更多选择", Access.MENU)
        w.button("反选", Access.MENU)
        w.button("选中项的更多操作", Access.BUTTON)
        w.button("属性", Access.MENU)
        w.wait_for("包内路径  more.md")
        w.wait_for("已知大小  2 字节")
        w.shot("03-inverted")
        w.key(wc.VK_ESCAPE)
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("刷新", Access.MENU)
        w.absent("选中项的更多操作")
        only(w, "first.txt", "second.txt", "more.md")
        w.shot("04-refresh")
    require(hashes([sample]) == before, "Reading selection properties changed the archive")
    result.update(originals=before)


def encoding(exe, root, out, result):
    # The four GBK bytes here also form legal UTF-8. Leave the UTF-8 flag unset.
    name = "目录.txt"
    raw = name.encode("gbk")
    template = b"gbk0.txt"
    data = archive({template.decode(): b"fixture plain filename"})
    require(len(template) == len(raw) and data.count(template) == 2, "ZIP fixture layout changed")
    paths = [root / "legacy.zip", root / "peer.zip"]
    for path in paths:
        with path.open("xb") as f:
            f.write(data.replace(template, raw))
        with zipfile.ZipFile(path) as z:
            member, = z.infolist()
            require(not (member.flag_bits & 0x800) and member.filename.encode("cp437") == raw,
                    "Not a plain CP936 ZIP")
            require(z.testzip() is None, "Bad ZIP fixture")
    before = hashes(paths)

    def open_settings(w):
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("文件名编码…", Access.MENU)
        w.wait_for("条目 1", Access.ENTRY)

    with launch(exe, paths, root / "profile", out, result) as w:
        w.wait_for(paths[1].name, Access.TAB)
        w.button(paths[0].name, Access.TAB)
        title(w, paths[0].name)
        only(w, name)
        open_settings(w)
        w.shot("00-auto")
        w.button("仅当前压缩包 自动识别")
        w.wait_for("简体中文 GBK", Access.MENU)
        choices = {i.name for i in w.ax.snapshot() if i.role == Access.MENU}
        expected = {"自动识别", "UTF-8", "简体中文 GBK", "繁体中文 Big5", "韩文",
                    "日文 Shift-JIS", "OEM US", "俄文 OEM"}
        require(choices == expected, f"Different filename encodings: {choices}")
        w.shot("01-choices")
        w.button("OEM US", Access.MENU)
        w.wait_for("条目 1", Access.ENTRY)
        w.shot("02-oem")
        w.button("应用", Access.BUTTON)
        only(w, raw.decode("cp437"))
        w.shot("03-changed")
        w.button(paths[1].name, Access.TAB)
        only(w, name)
        w.shot("04-other")
        w.button(paths[0].name, Access.TAB)
        only(w, raw.decode("cp437"))
        open_settings(w)
        w.button("仅当前压缩包 OEM US")
        w.button("简体中文 GBK", Access.MENU)
        w.wait_for("条目 1", Access.ENTRY)
        w.shot("05-gbk")
        w.button("应用", Access.BUTTON)
        only(w, name)
        w.shot("06-restored")
        w.button(name, Access.ENTRY)
        w.key(wc.VK_SPACE)
        w.wait_for("复制文本", Access.BUTTON)
        w.shot("07-preview", .45)
        w.key(wc.VK_ESCAPE)
        only(w, name)
    require(hashes(paths) == before, "Changing filename interpretation altered an archive")
    result.update(originals=before, raw_name=raw.hex())


def tabstrip(exe, root, out, result):
    paths = [zip_file(root, f"工程档案-{n:02d}.zip", {f"data-{n:02d}.txt": b"hello"}) for n in range(10)]
    before = hashes(paths)
    with launch(exe, paths, root / "profile", out, result) as w:
        w.wait_for(paths[-1].name, Access.TAB)
        scale = w.input.scale
        w.input.resize(round(780 * scale), round(525 * scale))
        w.shot("00-overflow", .4)
        w.wheel(-32, x=305, y=23)
        w.button(paths[0].name, Access.TAB)
        title(w, paths[0].name)
        w.shot("01-first")
        w.wheel(32, x=305, y=23)
        w.button(paths[-1].name, Access.TAB)
        title(w, paths[-1].name)
        w.shot("02-last")
        w.key(wc.VK_HOME)
        title(w, paths[0].name)
        w.ax.point(paths[0].name, Access.TAB)
        w.shot("03-home")
        w.key(wc.VK_END)
        title(w, paths[-1].name)
        w.ax.point(paths[-1].name, Access.TAB)
        w.key(wc.VK_APPS)
        w.button("关闭其他标签", Access.MENU)
        w.absent(paths[0].name)
        only(w, "data-09.txt")
        require(len([i for i in w.ax.snapshot() if i.role == Access.TAB]) == 1,
                "Closing sibling archives left another tab")
        w.shot("04-others-closed")
    require(hashes(paths) == before, "Closing sibling tabs changed original archives")
    result.update(originals=before)


if __name__ == "__main__":
    scenarios = (columns, tabs, tree, viewport, selection, encoding, tabstrip)
    raise SystemExit(main({fn.__name__: fn for fn in scenarios}))
