"""Verify compact compression forms without starting Explorer.

Each case uses a new profile, two ordinary folders and an owned HWND. The
arguments are passed directly. Explorer, shell menus and global input are not used.
"""
from functools import partial
import hashlib
import random

import win32con as wc
import win32gui

from creation_controls import seed
from workbench import Access, launch, main, require, until
from workbench_sources import strict_zip
from workbench_tool_return import private

TITLE = "还有压缩请求待确认"
RETURN = "返回压缩"
EXIT = "放弃剩余并退出"
COUNT = "还有 1 份压缩请求等待确认"
KEEP = "原文件保留"
START = "开始压缩"


def proof(path):
    info = path.stat()
    return [info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns,
            hashlib.sha256(path.read_bytes()).hexdigest()]


def prompt(w, folder, other):
    w.wait_for(START, Access.BUTTON)
    w.wait_for("共 1 项")
    w.wait_for("文件夹  " + folder.name, Access.ENTRY)
    w.absent("文件夹  " + other.name)
    w.absent("最近打开")


def close_request(w):
    w.app.check(w.hwnd)
    win32gui.PostMessage(w.hwnd, wc.WM_CLOSE, 0, 0)
    w.record["actions"].append(["WM_CLOSE"])
    w.wait_for(TITLE)
    w.wait_for(RETURN, Access.BUTTON)
    w.wait_for(EXIT, Access.BUTTON)
    names = [i.name for i in w.ax.snapshot()]
    require(all(any(t in name for name in names) for t in (COUNT, KEEP)),
            "Missing pending count or original-file assurance")
    w.absent(START)


def view_receipts(w, folders, stage):
    w.button("最近结果", Access.BUTTON)
    w.wait_for("最近的压缩结果")
    names = [i.name for i in w.ax.snapshot()]
    for folder in folders:
        require(any(folder.name + ".zip" in item and "已完成" in item for item in names),
                "Missing receipt for a completed folder")
    w.absent(START)
    w.shot(stage)
    w.button("关闭", Access.BUTTON)
    w.absent("最近的压缩结果")


def exercise(exe, root, out, result, *, mode):
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Expected a native private fixture")
    profile = root / "profile"
    seed(profile, closeAfter=False, openAfter=False)
    data = root / "input"
    data.mkdir()
    folders = [data / "甲 设计", data / "乙 标注"]
    samples = {}
    for i, folder in enumerate(folders):
        folder.mkdir()
        member = folder / "交付.txt"
        samples[folder] = f"ordinary marker {i}\r\n".encode("ascii")
        if i == 0 and mode == "cancel_running":
            # A single incompressible member gives a real worker time to notice
            # cancellation. A completed first job is never a valid substitute.
            samples[folder] = random.Random(2026).randbytes(96 * 1024 * 1024)
        member.write_bytes(samples[folder])
    first, second = folders
    sources = [folder / "交付.txt" for folder in folders]
    before = [proof(p) for p in sources]

    def verify(completed):
        outputs = {}
        expected_paths = set(folders + sources)
        for folder in completed:
            archive = data / (folder.name + ".zip")
            expected_paths.add(archive)
            outputs[archive.name] = strict_zip(
                archive, {folder.name + "/交付.txt": samples[folder]}
            )
        require(set(data.rglob("*")) == expected_paths, "Unexpected or missing fixture output")
        require([proof(p) for p in sources] == before, "A source changed")
        return outputs

    with launch(exe, ["--compress-folder", first, second], profile,
                out, result, accept_exit=True) as w:
        private(w, exe, profile)
        prompt(w, first, second)
        w.wait_for("跳过这份", Access.BUTTON)
        w.wait_for("等待确认 1 份")
        w.shot("01-first")
        if mode == "skip":
            w.button("跳过这份", Access.BUTTON)
        elif mode == "cancel_running":
            w.button(START, Access.BUTTON)
            w.wait_for("等待确认 1 份")
            w.button("取消", Access.BUTTON)
            w.wait_for("已取消")
            w.wait_for("继续下一份", Access.BUTTON)
            w.shot("02-cancelled")
            verify([])
            w.button("继续下一份", Access.BUTTON)
        else:
            close_request(w)
            w.shot("02-confirm")
            verify([])
            if mode == "abandon":
                w.button(EXIT, Access.BUTTON)
                until(lambda: not w.app.alive(), "Explicit abandonment did not exit", 5)
            else:
                w.button(RETURN, Access.BUTTON)
                w.absent(TITLE)
                prompt(w, first, second)
                w.shot("03-return")
                verify([])
                w.button(START, Access.BUTTON)
        if mode != "abandon":
            prompt(w, second, first)
            w.absent("等待确认 1 份")
            w.absent("跳过这份")
            w.shot("04-second")
            if mode == "resume":
                form_size = win32gui.GetClientRect(w.hwnd)
                view_receipts(w, [first], "04a-first-result")
                prompt(w, second, first)
                until(lambda: win32gui.GetClientRect(w.hwnd) == form_size,
                      "Closing receipts left the creation sheet at the compact size")
                w.shot("04b-restored")
            elif mode == "skip":
                w.absent("最近结果")
            result["before_last"] = verify([first] if mode == "resume" else [])
            w.button(START, Access.BUTTON)
            w.wait_for("查看结果", Access.BUTTON)
            w.absent(START)
            w.shot("05-finished")
            if mode == "resume":
                view_receipts(w, folders, "06-results")
                w.wait_for("查看结果", Access.BUTTON)
            w.button("关闭", Access.BUTTON)
            until(lambda: not w.app.alive(), "Closing completed queue did not exit", 5)
    done = {"resume": folders, "skip": [second], "abandon": [], "cancel_running": [second]}[mode]
    result.update(verified=verify(done), originals_unchanged=True, mode=mode)


if __name__ == "__main__":
    raise SystemExit(main({k: partial(exercise, mode=k)
                           for k in ("resume", "skip", "abandon", "cancel_running")}))
