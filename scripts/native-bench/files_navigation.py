"""Navigate ordinary local folders and an archive in the private F6 window.

Only target a verified window on the test desktop. Modifier chords are left
to the Rust routing tests because posted keys cannot establish physical state.
No archive contents are opened externally or written to the file system.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import zipfile

import win32con as wc
import win32gui

from benchmark import binding
from files import Driver, TITLE, debug_binding, until
from host import digest, private_app, require, temporary_data
from inputs import WindowInput
from native_access import Access


def fixture(folder):
    folder.mkdir()
    for i in range(1002):
        (folder / f"folder-{i:04d}").mkdir()
    archive = folder / "paging.zip"
    with zipfile.ZipFile(archive, "x") as payload:
        member = zipfile.ZipInfo("资料/说明.txt", date_time=(2026, 1, 1, 12, 0, 0))
        payload.writestr(member, b"read-only listing")
    return archive


def inventory(folder):
    return {
        p.relative_to(folder).as_posix(): (p.stat().st_ino, digest(p) if p.is_file() else None)
        for p in folder.rglob("*")
    }


def check_focus(gui, label, role):
    def matched():
        return any(item.role == role and item.name.strip() == label and item.focus
                   for item in gui.access.snapshot())
    until(gui.app, matched, "Keyboard focus on " + label, timeout=3)
    gui.info["focus"].append(label)


def status(gui, text):
    gui.access.find(text, timeout=4)
    gui.info["announcements"].append(text)


def click(gui, name):
    gui.click(*gui.access.point(name, Access.BUTTON))


def load_next(gui, label, capture):
    gui.key(wc.VK_APPS)
    gui.access.find(label, Access.MENU, timeout=2)
    check_focus(gui, "自动刷新", Access.MENU)
    gui.key(wc.VK_UP)
    check_focus(gui, label, Access.MENU)
    gui.snap(capture)
    gui.key(wc.VK_RETURN)
    gui.info["entry"][label] = "Apps, Up, Enter"


def exercise(gui, folder, expected):
    first = "右侧，已加载 1000 / 1003 项，已选 0 项"
    status(gui, first)
    gui.key(wc.VK_TAB)
    click(gui, "右侧 目录树")
    gui.access.find("右侧 继续加载 工作区", Access.BUTTON, timeout=3)
    load_next(gui, "继续加载子目录", "01-tree-menu")
    status(gui, first)
    until(gui.app, lambda: not any(i.name == "右侧 继续加载 工作区"
                                    for i in gui.access.snapshot()), "Tree continuation", timeout=4)
    gui.key(wc.VK_END)
    check_focus(gui, "右侧 folder-1001", gui.access.api.UIA_TreeItemControlTypeId)
    gui.snap("02-tree-last")
    click(gui, "右侧 目录树")
    gui.key(wc.VK_HOME)
    gui.key(wc.VK_END)
    check_focus(gui, "右侧 folder-0999", Access.ENTRY)
    status(gui, "右侧，已加载 1000 / 1003 项，已选 1 项")

    click(gui, "右侧 搜索  Ctrl+F")
    gui.input.text("folder-1001")
    status(gui, "右侧，匹配 0 项，已加载 1000 / 1003，已选 0 项")
    gui.snap("03-filter-incomplete")
    gui.key(wc.VK_RETURN)
    load_next(gui, "继续加载", "04-list-menu")
    status(gui, "右侧，1 项，已选 0 项")
    gui.key(wc.VK_HOME)
    check_focus(gui, "右侧 folder-1001", Access.ENTRY)
    status(gui, "右侧，1 项，已选 1 项")
    gui.snap("05-filter-loaded")
    gui.key(wc.VK_RETURN)
    status(gui, "右侧，0 项，已选 0 项")
    gui.key(wc.VK_BACK)
    status(gui, "右侧，1 项，已选 0 项")
    check_focus(gui, "右侧 folder-1001", Access.ENTRY)
    gui.snap("06-local-return")
    gui.key(wc.VK_ESCAPE)
    full = "右侧，1003 项，已选 0 项"
    status(gui, full)
    check_focus(gui, "右侧 folder-0999", Access.ENTRY)
    click(gui, "右侧 后退  Alt+←")
    status(gui, "右侧，0 项，已选 0 项")
    click(gui, "右侧 前进  Alt+→")
    status(gui, full)
    check_focus(gui, "右侧 folder-0999", Access.ENTRY)
    gui.snap("07-history-restored")

    gui.input.resize(round(gui.scale * 820), round(gui.scale * 490))
    gui.key(wc.VK_TAB)
    gui.key(wc.VK_HOME)
    check_focus(gui, "左侧 资料", Access.ENTRY)
    gui.key(wc.VK_RETURN)
    until(gui.app, lambda: any(i.role == Access.ENTRY and i.name.startswith("左侧 说明.txt ")
                               for i in gui.access.snapshot()), "ZIP child", timeout=4)
    gui.snap("08-archive-child")
    gui.key(wc.VK_BACK)
    gui.key(wc.VK_HOME)
    check_focus(gui, "左侧 资料", Access.ENTRY)
    status(gui, full)
    gui.snap("09-archive-return")

    # Mutate only our own fixture, outside the app and while the child is
    # active. A previous history step must never be reused by path alone.
    click(gui, "右侧 后退  Alt+←")
    status(gui, "右侧，0 项，已选 0 项")
    require(inventory(folder) == expected, "Browsing changed the original fixture")
    extra = folder / "folder-1002"
    extra.mkdir()
    expected[extra.name] = (extra.stat().st_ino, None)
    gui.key(wc.VK_BACK)
    status(gui, "右侧，已加载 1000 / 1004 项，已选 0 项")
    status(gui, "文件夹已更改，已从首页重新加载。")
    require(not any(e.role == Access.ENTRY and e.focus for e in gui.access.snapshot()),
            "A stale item gained focus")
    gui.snap("10-changed-folder")


def run(exe, out, record):
    with temporary_data() as root:
        folder = root / "工作区"
        archive = fixture(folder)
        expected = inventory(folder)
        require(len(expected) == 1003, "Unexpected fixture")
        record["zip_sha256"] = digest(archive)
        with private_app(exe, [archive], root / "profile", record) as app:
            main = app.hwnd(45, lambda h: archive.name in win32gui.GetWindowText(h))
            WindowInput(app, main).key(wc.VK_F6)
            hwnd = app.hwnd(15, lambda h: h != main and win32gui.GetWindowText(h) == TITLE)
            record["window"] = app.info(hwnd)
            gui = Driver(app, hwnd, out, record)
            try:
                exercise(gui, folder, expected)
                require(inventory(folder) == expected, "Browsing changed the fixture")
            except Exception:
                if app.alive() and hwnd in app.windows():
                    gui.snap("failure")
                    record["last_view"] = [vars(e) for e in gui.access.snapshot()]
                raise
            gui.check()
            win32gui.PostMessage(hwnd, wc.WM_CLOSE, 0, 0)
            until(app, lambda: hwnd not in app.windows(), "Closing file manager")
            app.check(main)
        require(inventory(folder) == expected, "Inventory changed during shutdown")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--debug", action="store_true")
    args = parser.parse_args()
    exe = args.candidate.resolve(strict=True)
    require(exe.name.lower() == "qing-zip.exe" and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Expected an isolated native build")
    describe = debug_binding if args.debug else binding
    record = dict(complete=False, build=describe(exe), debug=args.debug, captures={},
                  utc=datetime.now(timezone.utc).isoformat(), scope="local and ZIP browsing",
                  focus=[], announcements=[], entry={})
    args.out.mkdir(parents=True, exist_ok=False)
    try:
        run(exe, args.out, record)
        require(describe(exe) == record["build"], "Build changed during verification")
        record["complete"] = True
    except Exception as error:
        record["error"] = repr(error)
        raise
    finally:
        (args.out / "receipt.json").write_text(
            json.dumps(record, ensure_ascii=False, indent=2, default=str), encoding="utf-8")


if __name__ == "__main__":
    main()
