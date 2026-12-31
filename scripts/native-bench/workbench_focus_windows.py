"""Exercise auxiliary keyboard focus on private qing-zip windows.

Only generated, ordinary ZIPs and folders. The Files cases never initiate
a transfer. No external editor, shell setting, clipboard or chooser is used.
"""
from __future__ import annotations

from contextlib import contextmanager
import hashlib

import win32con as wc
import win32gui

from browser import view
from browser_scale import fixture
from inputs import WindowInput
from workbench import Access, cached_observation, Window, archive, launch, main, require, until
from workbench_batch import batch
from workbench_focus import focus

FILES = "文件管理 · qing-zip"
SYSTEM = "系统集成 · qing-zip"
NAME = "文件夹名称"
ENTRY = "输入压缩包的完整路径"


class Auxiliary(Window):
    def __init__(self, workspace, hwnd):
        self.app, self.hwnd = workspace.app, hwnd
        self.out, self.record = workspace.out, workspace.record
        self.input, self.ax = WindowInput(self.app, hwnd), Access(self.app, hwnd)
        self.record["auxiliary"] = self.app.info(hwnd)


@contextmanager
def auxiliary(workspace, title):
    app = workspace.app
    hwnd = app.hwnd(predicate=lambda h: h != workspace.hwnd and win32gui.GetWindowText(h) == title)
    window = Auxiliary(workspace, hwnd)
    try:
        yield window
    except Exception as error:
        # Nested auxiliary windows share the case directory. Preserve each
        # capture without obscuring the original assertion.
        try:
            if app.alive() and hwnd in app.windows():
                window.shot(f"failure-auxiliary-{hwnd}")
                evidence = window.record.setdefault("last_auxiliary", {})
                evidence[title] = [i.name for i in window.ax.snapshot()][:50]
        except Exception as capture_error:
            error.add_note(f"Auxiliary capture failed: {capture_error}")
        raise
    else:
        app.check(hwnd)
        win32gui.PostMessage(hwnd, wc.WM_CLOSE, 0, 0)
        until(lambda: hwnd not in app.windows(), "Auxiliary window did not close", 5)


def expect_focus(w, expected):
    observed = []

    def ready():
        observed[:] = focus(w)
        return observed == [expected]

    try:
        until(ready, "Focus mismatch", 2)
    except TimeoutError as exc:
        raise AssertionError(f"Expected focus {expected}, observed {observed}") from exc
    finally:
        w.record.setdefault("focus", []).append(dict(expected=expected, observed=observed))


def tabs(w, *expected):
    for name in expected:
        w.key(wc.VK_TAB)
        expect_focus(w, name)


def characters(w, field, text):
    expect_focus(w, field)
    require(all(c.isprintable() and ord(c) < 65536 for c in text), "Unexpected input")
    w.app.check(w.hwnd)
    for char in text:
        win32gui.PostMessage(w.hwnd, wc.WM_CHAR, ord(char), 1)
    w.record["actions"].append(["WM_CHAR", text])


def row(w, side, name):
    prefix = f"{side}侧 {name}"
    matches = []

    def ready():
        matches[:] = [i.name for i in w.ax.snapshot()
                      if i.role == Access.ENTRY and (i.name == prefix or i.name.startswith(prefix+" "))]
        return len(matches) == 1

    until(ready, f"Missing or ambiguous row {prefix}")
    return matches[0]


@contextmanager
def files(exe, root, out, result):
    folder = root/"source"
    folder.mkdir()
    path = folder/"fixture.zip"
    original = archive({"inside/inner.txt": b"archive member", "keep.txt": b"keep"})
    with path.open("xb") as output:
        output.write(original)
    disk = folder/"outside"
    disk.mkdir()
    (disk/"local.txt").write_bytes(b"local file")
    with launch(exe, [path], root/"profile", out, result) as main_window:
        main_window.wait_for("keep.txt", Access.ENTRY)
        main_window.key(wc.VK_F6)
        with auxiliary(main_window, FILES) as w:
            row(w, "左", "inside")
            row(w, "右", disk.name)
            yield w, folder
    require(path.read_bytes() == original, "Source archive changed")
    require((disk/"local.txt").read_bytes() == b"local file", "Local file changed")
    expected = {"fixture.zip", "outside", "outside/local.txt"}
    if name := result.get("created"):
        expected.add(name)
        require((folder/name).is_dir(), "Missing output directory")
    actual = {p.relative_to(folder).as_posix() for p in folder.rglob("*")}
    require(actual == expected, f"Unexpected output inventory: {actual}")
    result.update(original=hashlib.sha256(original).hexdigest(), inventory=sorted(actual))


@cached_observation
def selected(w, names):
    """Read actual check states independently of keyboard focus."""
    ax = w.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    query = ax.client.CreateCacheRequest()
    state = getattr(api, "UIA_ToggleToggleStatePropertyId", 30086)
    for prop in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId, state):
        query.AddProperty(prop)
    rows = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    actual = {}
    for index in range(rows.Length):
        item = rows.GetElement(index)
        if item.CachedProcessId == ax.app.pid and item.CachedName in names:
            actual[item.CachedName] = item.GetCachedPropertyValue(state)
    w.record.setdefault("checked", []).append(actual)
    require(actual == names, f"Unexpected selection {actual}, expected {names}")


def selection(exe, root, out, result, icons):
    path = root/"items.zip"
    data = archive({f"row-{i:03d}.txt": b"private" for i in range(256)})
    with path.open("xb") as output:
        output.write(data)
    first, second = "row-000.txt", "row-001.txt"
    a, b = "选择 "+first, "选择 "+second
    with launch(exe, [path], root/"profile", out, result) as w:
        w.wait_for(first, Access.ENTRY)
        if icons:
            view(w, "大图标")
            w.wait_for("缩小图标", Access.BUTTON)
        w.button(first, Access.ENTRY)
        expect_focus(w, first)
        w.shot("01-selected")
        w.button(b)
        selected(w, {a: 1, b: 1})
        expect_focus(w, second)
        w.shot("02-both")
        w.button(b)
        selected(w, {a: 1, b: 0})
        expect_focus(w, second)
        w.shot("03-cursor")
        w.wheel(18)
        w.absent(second)
        require(first not in focus(w), "Offscreen selection stole focus")
        w.shot("04-scrolled")
        w.key(wc.VK_HOME)
        expect_focus(w, first)
        w.key(wc.VK_END)
        expect_focus(w, "row-255.txt")
        w.shot("05-end")
    require(path.read_bytes() == data, "Selection changed the archive")
    result["original"] = hashlib.sha256(data).hexdigest()


@cached_observation
def focused_identity(w, expected):
    """Inspect only the live children of our own HWND, never a global event hook."""
    expect_focus(w, expected)
    ax = w.ax
    ax.app.check(ax.hwnd)
    nodes = ax.root.FindAllBuildCache(ax.api.TreeScope_Children, ax.filter, ax.query)
    ids = []
    for i in range(nodes.Length):
        node = nodes.GetElement(i)
        if (node.CachedProcessId == ax.app.pid and node.CachedControlType == Access.ENTRY
                and node.CachedHasKeyboardFocus and node.CachedName == expected):
            ids.append(list(node.GetRuntimeId()))
    require(len(ids) == 1 and ids[0], "Missing unique runtime ID for focused item")
    return ids[0]


def large_cursor(exe, root, out, result):
    path = fixture(root, "cursor.zip", (f"照片-{i:05}.txt" for i in range(100_000)))
    before = hashlib.sha256(path.read_bytes()).hexdigest()
    first, last = "照片-00000.txt", "照片-99999.txt"
    sequences = result["sequences"] = []
    with launch(exe, [path], root/"profile", out, result) as w:
        w.button(first, Access.ENTRY)
        for n, (name, move, edge) in enumerate([
            (last, wc.VK_END, wc.VK_DOWN), (first, wc.VK_HOME, wc.VK_UP),
        ], 1):
            w.key(move)
            ids = [focused_identity(w, name)]
            for key in [move, edge, edge]:
                w.key(key)
                ids.append(focused_identity(w, name))
            sequences.append(dict(name=name, runtime_ids=ids))
            w.shot(f"{n:02d}-boundary")
        w.key(wc.VK_DOWN)
        expect_focus(w, "照片-00001.txt")
        w.key(wc.VK_UP)
        first_again = focused_identity(w, first)
        w.shot("03-back")
    require(hashlib.sha256(path.read_bytes()).hexdigest() == before, "Input changed")
    result.update(original=before, first_again=first_again)
    require(all(all(item == seq["runtime_ids"][0] for item in seq["runtime_ids"])
                for seq in sequences), "Same focused row changed identity at a list boundary")
    # A real move invalidates pending pointer actions, so it may issue a new ID.
    require(first_again != sequences[0]["runtime_ids"][0], "Different rows reused the same ID")


def details(exe, root, out, result):
    selection(exe, root, out, result, False)


def tiles(exe, root, out, result):
    selection(exe, root, out, result, True)


def panes(exe, root, out, result):
    with files(exe, root, out, result) as (w, _):
        w.button(row(w, "左", "inside"), Access.ENTRY)
        w.submit()
        member = row(w, "左", "inner.txt")
        w.key(wc.VK_HOME)
        expect_focus(w, member)
        w.shot("01-archive")
        w.key(wc.VK_TAB)
        w.key(wc.VK_HOME)
        expect_focus(w, row(w, "右", "outside"))
        w.submit()
        local = row(w, "右", "local.txt")
        w.key(wc.VK_HOME)
        expect_focus(w, local)
        w.shot("02-local")
        tabs(w, member, local)
        w.key(wc.VK_SPACE)
        expect_focus(w, local)
        w.button("右侧 搜索  Ctrl+F")
        expect_focus(w, "右侧搜索此位置")
        w.shot("03-search")
        w.key(wc.VK_ESCAPE)
        w.absent("右侧搜索此位置")
        w.key(wc.VK_HOME)
        expect_focus(w, local)
        w.key(wc.VK_BACK)
        row(w, "右", "outside")
        row(w, "左", "inner.txt")
        w.shot("04-independent")


def folder_sheet(w, parent):
    w.key(wc.VK_F7)
    w.wait_for(NAME, Access.EDIT)
    w.wait_for(str(parent))
    expect_focus(w, NAME)


def create_folder(exe, root, out, result):
    with files(exe, root, out, result) as (w, folder):
        item = row(w, "右", "fixture.zip")
        w.button(item, Access.ENTRY)
        expect_focus(w, item)
        for n in range(8):
            folder_sheet(w, folder)
            tabs(w, "取消", "创建", NAME)
            if n == 0:
                w.shot("01-new")
            if n % 2:
                tabs(w, "取消")
                w.key(wc.VK_SPACE)
            else:
                w.key(wc.VK_ESCAPE)
            w.absent(NAME)
            expect_focus(w, item)
        result["cancel_cycles"] = 8
        folder_sheet(w, folder)
        name = "新建 目录"
        characters(w, NAME, name)
        tabs(w, "取消", "创建")
        w.shot("02-confirm")
        w.submit()
        w.absent(NAME)
        created = folder/name
        entry = row(w, "右", name)
        expect_focus(w, entry)
        require(created.is_dir() and not any(created.iterdir()), "Expected an empty directory")
        before = created.stat()
        result["created"] = name
        w.shot("03-created")
        folder_sheet(w, folder)
        characters(w, NAME, name)
        w.submit()
        w.wait_for("同名项目已存在，请换一个名称。")
        require(not any("os error" in i.name for i in w.ax.snapshot()), "Diagnostic not collapsed")
        w.shot("04-conflict")
        w.button("技术信息", Access.BUTTON)
        w.wait_for("收起技术信息", Access.BUTTON)
        details = [i.name for i in w.ax.snapshot() if "commit private output:" in i.name]
        require(len(details) == 1 and details[0].endswith(("(os error 80)", "(os error 183)")),
                "Original diagnostic not preserved")
        w.shot("05-diagnostic")
        w.button("收起技术信息", Access.BUTTON)
        w.absent(details[0])
        w.wait_for("同名项目已存在，请换一个名称。")
        w.key(wc.VK_ESCAPE)
        w.absent(NAME)
        require(created.is_dir() and not any(created.iterdir()), "Conflict changed the directory")
        require(before.st_ino and before.st_ino == created.stat().st_ino,
                "Conflict replaced the existing directory")
        result["conflict_preserved"] = True


def batch_path(exe, root, out, result):
    path = root/"two words.zip"
    original = archive({"member.txt": b"private"})
    with path.open("xb") as output:
        output.write(original)
    with launch(exe, [], root/"profile", out, result) as w, batch(w) as b:
        b.button("输入路径  Ctrl+L")
        expect_focus(b, ENTRY)
        tabs(b, "取消")
        b.key(wc.VK_SPACE)
        b.absent(ENTRY)
        require(not b.rows(), "Cancelling added a path")
        b.button("输入路径  Ctrl+L")
        expect_focus(b, ENTRY)
        characters(b, ENTRY, str(path))
        tabs(b, "取消", "添加")
        b.shot("01-add")
        b.submit()
        b.absent(ENTRY)
        until(lambda: len(b.rows()) == 1 and str(path) in b.rows()[0], "Missing input")
        b.shot("02-one")
    require(path.read_bytes() == original, "Batch changed input")
    result["original"] = hashlib.sha256(original).hexdigest()


def system_tabs(exe, root, out, result):
    with launch(exe, [], root/"profile", out, result) as w:
        w.button("工具箱")
        w.button("搜索工具", Access.EDIT)
        characters(w, "搜索工具", "文件关联")
        w.wait_for("找到 1 个工具")
        w.button("文件关联", Access.BUTTON)
        with auxiliary(w, SYSTEM) as s:
            s.wait_for("文件关联", Access.TAB)
            for forbidden in ["刷新状态", "Windows 默认应用", "保存所选格式"]:
                s.absent(forbidden)
            s.shot("01-isolated")
            tabs(s, "右键菜单")
            s.key(wc.VK_SPACE)
            expect_focus(s, "右键菜单")
            s.shot("02-menu")
            tabs(s, "右键菜单", "文件关联")
            s.submit()
            # On entry the keyboard moves into the read-only format list.
            expect_focus(s, ".zip，未读取，默认应用未读取")
            s.key(wc.VK_DOWN)
            expect_focus(s, ".7z，未读取，默认应用未读取")
            s.shot("03-formats")
    result["isolated_navigation"] = True


if __name__ == "__main__":
    cases = (panes, create_folder, batch_path, system_tabs, details, tiles, large_cursor)
    raise SystemExit(main({case.__name__: case for case in cases}))
