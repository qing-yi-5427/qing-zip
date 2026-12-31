"""Review, cancel, then refuse a stale dual-pane overwrite on a private desktop.

There is no successful overwrite or move here. One ordinary ZIP member maps
to an existing temporary file. The rejection additionally holds a read handle
which denies deletion, and must report a stale inventory, never a write error.
"""
from __future__ import annotations

import argparse
from contextlib import contextmanager
from datetime import datetime, timezone
import json
from pathlib import Path
import zipfile

import win32con as wc
import win32file
import win32gui

from benchmark import binding
from files import Driver, TITLE, debug_binding, until
from host import digest, private_app, require, temporary_data
from inputs import WindowInput
from native_access import Access


def fixture(folder):
    target = folder / "资料" / "日报" / "report.txt"
    target.parent.mkdir(parents=True)
    target.write_bytes(b"older report")
    archive = folder / "reports.zip"
    with zipfile.ZipFile(archive, "x") as payload:
        member = zipfile.ZipInfo("资料/日报/report.txt", date_time=(2026, 1, 1, 12, 0, 0))
        payload.writestr(member, b"archive bytes must never be published")
    return archive, target


def inventory(folder):
    return {
        p.relative_to(folder).as_posix(): (p.stat().st_ino, digest(p) if p.is_file() else None)
        for p in folder.rglob("*")
    }


@contextmanager
def read_pin(path):
    handle = win32file.CreateFile(str(path), wc.GENERIC_READ, wc.FILE_SHARE_READ, None,
                                  wc.OPEN_EXISTING, wc.FILE_ATTRIBUTE_NORMAL, None)
    try:
        yield
    finally:
        handle.Close()


def exercise(gui, folder, target):
    info = gui.info
    initial = inventory(folder)
    require(len(initial) == 4, "Unexpected initial inventory")
    gui.access.find("停止并提示", Access.BUTTON)
    gui.key(wc.VK_HOME)
    gui.click(*gui.access.point("停止并提示", Access.BUTTON))
    gui.click(*gui.access.point("替换", Access.MENU))
    gui.access.find("替换", Access.BUTTON)
    gui.snap("01-ready")
    with read_pin(target):
        gui.key(wc.VK_F5)
        gui.access.find("确认替换", Access.BUTTON)
        info["summary"] = gui.access.find("将合并 2 个文件夹，替换 1 个同名文件。").name
        gui.snap("02-confirm")
        # A default Enter must not activate the newly opened confirmation.
        gui.key(wc.VK_RETURN)
        gui.access.find("确认替换", Access.BUTTON)
        gui.click(*gui.access.point("取消", Access.BUTTON))
        gui.access.find("替换", Access.BUTTON)
    require(inventory(folder) == initial, "Cancel or Enter changed the inventory")
    gui.snap("03-cancelled")
    info["cancelled"] = True

    gui.key(wc.VK_F5)
    gui.access.find("确认替换", Access.BUTTON)
    gui.input.resize(round(gui.scale * 820), round(gui.scale * 490))
    gui.snap("04-compact")
    gui.access.find(info["summary"])
    gui.access.point("取消", Access.BUTTON)
    gui.access.point("确认替换", Access.BUTTON)
    # The file belongs to this test and is deliberately modified in place.
    # Do not add/remove names, including in the nested directory.
    target.write_bytes(b"independent edit while the sheet was open")
    current = inventory(folder)
    require(initial.keys() == current.keys(), "Membership changed during fixture edit")
    require(all(initial[name][0] == current[name][0] for name in initial), "Identity changed")
    require([name for name in current if current[name] != initial[name]]
            == [target.relative_to(folder).as_posix()], "Unexpected changes during fixture edit")
    with read_pin(target):
        gui.click(*gui.access.point("确认替换", Access.BUTTON))
        refusal = "目标位置已发生变化，未执行操作。请刷新后重新确认。"
        gui.access.find(refusal, timeout=12)
        gui.snap("05-refused")
        info["refusal"] = refusal
        require(inventory(folder) == current, "Refusal changed the fixture")
    info["files"] = current
    return current


def run(exe, out, record):
    with temporary_data() as root:
        folder = root / "交接"
        archive, target = fixture(folder)
        with private_app(exe, [archive], root / "profile", record) as app:
            main = app.hwnd(45, lambda h: archive.name in win32gui.GetWindowText(h))
            WindowInput(app, main).key(wc.VK_F6)
            hwnd = app.hwnd(15, lambda h: h != main and win32gui.GetWindowText(h) == TITLE)
            record["window"] = app.info(hwnd)
            gui = Driver(app, hwnd, out, record)
            try:
                expected = exercise(gui, folder, target)
            except Exception:
                if app.alive() and hwnd in app.windows():
                    gui.snap("failure")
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
                  utc=datetime.now(timezone.utc).isoformat(), scope="review, cancel, stale refusal")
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
