"""Locate a local copy in a filtered folder. A different folder must not inherit it."""
import argparse
import json
import os
from pathlib import Path
import zipfile

import win32con as wc
import win32gui

from files import Driver, TITLE, debug_binding, until
from files_drag import drag
from files_review import inventory
from host import private_app, require, temporary_data
from inputs import WindowInput
from native_access import Access


def exercise(gui, changed, archive, source):
    name = source.name
    row = name if source.is_dir() else name + " 6 B"

    def wait_row(side):
        until(gui.app, lambda: any(i.role == Access.ENTRY and i.name.strip() == f"{side} {row}"
                                  for i in gui.access.snapshot()), "Missing source", timeout=6)

    def button(label):
        gui.click(*gui.access.point(label, Access.BUTTON))

    def enter_folder():
        row = next(i for i in gui.access.snapshot()
                   if i.role == Access.ENTRY and i.name.strip() == "右侧 接收")
        gui.click(*gui.access.point(row.name, Access.ENTRY))
        gui.key(wc.VK_RETURN)
        gui.access.find("右侧 keep.txt 4 B", Access.ENTRY)

    def selected():
        items = gui.access.snapshot()
        return (any(i.role == Access.ENTRY and i.name == "右侧 report.txt 6 B" and i.focus
                    for i in items) and any(i.name == "右侧，2 项，已选 1 项" for i in items))

    gui.access.find("停止并提示", Access.BUTTON)
    if archive:
        wait_row("右侧")
        gui.snap("01-source")
        drag(gui, "右侧", name)
        gui.access.find("添加到压缩包")
    else:
        button("左侧 回到本地文件夹  Alt+↑")
        wait_row("左侧")
        enter_folder()
        gui.snap("01-source")
        drag(gui, "左侧", name)
        gui.access.find("复制文件")
    if changed:
        # Write in place during confirmation and restore the original size
        # and last-write timestamp. Never replace or move a destination.
        before = changed.stat()
        changed.write_bytes(b"edited")
        os.utime(changed, ns=(before.st_atime_ns, before.st_mtime_ns))
        after = changed.stat()
        require((before.st_ino, before.st_size, before.st_mtime_ns) ==
                (after.st_ino, after.st_size, after.st_mtime_ns), "Invalid edit fixture")
        prior = archive.read_bytes() if archive else None
        button("确认复制")
        def published():
            if archive:
                return archive.read_bytes() != prior
            return (source.parent / "接收" / name).exists()
        def terminal():
            return published() or any("来源" in i.name and "变化" in i.name
                                          for i in gui.access.snapshot())
        until(gui.app, terminal, "No stale-source decision", timeout=12)
        gui.info["edited_source_copied"] = published()
        gui.snap("02-decision")
        require(not published(), "Copied content edited after opening the confirmation")
        return
    button("确认复制")
    if source.is_dir():
        def copied():
            if archive:
                with zipfile.ZipFile(archive) as z:
                    return "资料/sub/report.txt" in z.namelist()
            return (source.parent / "接收" / name / "sub" / "report.txt").exists()
        until(gui.app, copied, "No folder output", timeout=15)
        gui.snap("02-published")
        return
    gui.access.find("已复制 1 个文件。  report.txt", timeout=15)
    gui.access.find("右侧 report.txt 6 B", Access.ENTRY)
    gui.access.find("定位结果", Access.BUTTON)
    button("右侧 搜索  Ctrl+F")
    gui.input.text("keep")
    gui.access.find("右侧，1 项，已选 0 项")
    gui.snap("02-filter")
    gui.key(wc.VK_RETURN)
    button("定位结果")
    until(gui.app, selected, "Locate the output behind a filter", timeout=5)
    gui.snap("03-selected")
    button("右侧 上一级  Alt+↑")
    gui.access.find("右侧 report.txt 6 B", Access.ENTRY)
    until(gui.app, lambda: any(i.name.startswith("右侧，3 项，") for i in gui.access.snapshot()),
          "Returned to parent", timeout=4)
    require(not any(i.name == "定位结果" for i in gui.access.snapshot()), "Location in wrong folder")
    gui.snap("04-outside")
    enter_folder()
    button("定位结果")
    until(gui.app, selected, "Locate after returning to destination", timeout=5)
    gui.snap("05-returned")
    gui.info.update(filter_cleared=True, other_folder_excluded=True, reentry_located=True)


def run(exe, out, info, changed, into_archive, nested):
    with temporary_data() as root:
        folder = root / "local"
        dst = folder / "接收"
        dst.mkdir(parents=True)
        relative = Path("资料/sub/report.txt" if nested else "report.txt")
        report = folder / relative
        report.parent.mkdir(parents=True, exist_ok=True)
        report.write_bytes(b"report")
        source = folder / relative.parts[0]
        (dst / "keep.txt").write_bytes(b"keep")
        path = folder / "材料.zip"
        with zipfile.ZipFile(path, "x") as archive:
            archive.writestr("说明.txt", b"start")
        before = inventory(folder)
        with private_app(exe, [path], root / "profile", info) as app:
            main = app.hwnd(45, lambda h: path.name in win32gui.GetWindowText(h))
            WindowInput(app, main).key(wc.VK_F6)
            hwnd = app.hwnd(15, lambda h: h != main and win32gui.GetWindowText(h) == TITLE)
            gui = Driver(app, hwnd, out, info)
            try:
                exercise(gui, report if changed else None, path if into_archive else None, source)
            except Exception:
                gui.snap("failure")
                print([item.name for item in gui.access.snapshot()][:48])
                raise
            gui.check()
            win32gui.PostMessage(hwnd, wc.WM_CLOSE, 0, 0)
            until(app, lambda: hwnd not in app.windows(), "Close F6")
        after = inventory(folder)
        if changed:
            require(report.read_bytes() == b"edited"
                    and set(after) == set(before)
                    and all(after[k] == v for k, v in before.items() if k != relative.as_posix()),
                    "Confirmation affected other files")
            info["change_retained"] = True
            return
        if nested:
            require(all(after.get(k) == v for k, v in before.items()
                        if not into_archive or k != path.name), "Changed unrelated input")
            if into_archive:
                with zipfile.ZipFile(path) as z:
                    require(z.read("说明.txt") == b"start" and z.read(relative.as_posix()) == b"report"
                            and sorted(n for n in z.namelist() if not n.endswith("/")) ==
                            sorted(["说明.txt", relative.as_posix()]) and set(after) == set(before),
                            "Unexpected archive")
            else:
                require((dst / relative).read_bytes() == b"report" and set(after) - set(before) ==
                        {"接收/资料", "接收/资料/sub", "接收/资料/sub/report.txt"}, "Unexpected copy")
            info["folder_verified"] = True
            return
        require((dst/"report.txt").read_bytes() == b"report" and
                set(after) - set(before) == {"接收/report.txt"} and
                all(after.get(k) == v for k, v in before.items()), "Unexpected output inventory")
        info["originals_unchanged"] = True


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--changed", action="store_true")
    parser.add_argument("--archive-changed", action="store_true")
    parser.add_argument("--folder", action="store_true")
    parser.add_argument("--import-folder", action="store_true")
    args = parser.parse_args()
    exe = args.candidate.resolve(strict=True)
    require(exe.name == "qing-zip.exe" and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Use an isolated native build")
    args.out.mkdir(parents=True, exist_ok=False)
    report = dict(complete=False, binding=debug_binding(exe), captures={})
    try:
        run(exe, args.out, report, args.changed or args.archive_changed,
            args.archive_changed or args.import_folder, args.folder or args.import_folder)
        report["complete"] = True
    finally:
        (args.out/"receipt.json").write_text(json.dumps(report, indent=2), encoding="utf8")
