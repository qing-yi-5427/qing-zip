"""Verify launch and independent window lifetimes with disposable profiles."""
from __future__ import annotations

from dataclasses import replace
import subprocess
import time

import win32api
import win32con as wc
import win32event
import win32gui
import win32job
import win32process

from host import environment, require
from workbench import Access, TEXT, Window, archive, capture, launch, main, same_archive, until


def close(app, hwnd):
    app.check(hwnd)
    win32gui.PostMessage(hwnd, wc.WM_CLOSE, 0, 0)


def forward(w, cwd, paths):
    """The guard allowed our parent before launch. Start the same binary in
    its private desktop, job and marked profile. Require a normal handoff."""
    app = w.app
    app.check(w.hwnd)
    startup = win32process.STARTUPINFO()
    startup.lpDesktop = w.record["desktop"]
    flags = wc.CREATE_UNICODE_ENVIRONMENT | wc.CREATE_SUSPENDED
    command = subprocess.list2cmdline([str(app.exe), *map(str, paths)])
    proc, thread, pid, _ = win32process.CreateProcess(
        str(app.exe), command, None, None, False, flags,
        environment(app.profile, False, {}), str(cwd), startup)
    try:
        try:
            win32job.AssignProcessToJobObject(app.job, proc)
        except Exception:
            win32api.TerminateProcess(proc, 1)
            raise
        win32process.ResumeThread(thread)
        require(win32event.WaitForSingleObject(proc, 6000) == win32event.WAIT_OBJECT_0,
                "The second instance did not exit after handoff")
        code = win32process.GetExitCodeProcess(proc)
        w.record.setdefault("secondary", []).append(dict(pid=pid, exit=code))
        require(code == 0, "Handoff rejected")
    finally:
        thread.Close()
        proc.Close()


def file_launch(exe, root, out, result):
    first = root/"原始.zip"
    first.write_bytes(archive({"已打开.txt": TEXT}))
    second = root/"再打开.zip"
    second.write_bytes(archive({"新标签.txt": b"2"}))
    missing = root/"已经移动.zip"
    with launch(exe, [missing, first], root/"profile", out, result) as w:
        w.wait_for("关闭", Access.BUTTON)
        w.shot("01-notice")
        w.key(wc.VK_ESCAPE)
        w.wait_for("已打开.txt", Access.ENTRY)
        forward(w, root, [second.name, second.name, missing.name])
        w.wait_for("关闭", Access.BUTTON)
        w.shot("02-forward-notice")
        w.key(wc.VK_ESCAPE)
        w.wait_for("新标签.txt", Access.ENTRY)
        forward(w, root, [first.name])
        w.wait_for("已打开.txt", Access.ENTRY)
        tabs = [i.name for i in w.ax.snapshot() if i.role == Access.TAB]
        require(tabs.count(first.name) == tabs.count(second.name) == 1, f"Wrong tabs {tabs}")
        w.shot("03-selected")
        result.update(tabs=tabs, relative_handoff=True)
    same_archive(first, {"已打开.txt": TEXT})
    same_archive(second, {"新标签.txt": b"2"})


def partial(exe, root, out, result):
    item = root/"列表.txt"
    item.write_bytes(TEXT)
    missing = root/"不可用.txt"
    args = ["--compress-files", item, missing]
    for action in ("cancel", "continue"):
        with launch(exe, args, root/"profile", out, result, accept_exit=True) as w:
            w.wait_for("用可用项目新建")
            w.absent("开始压缩")
            w.shot(f"01-{action}")
            if action == "cancel":
                w.button("取消")
                until(lambda: not w.app.alive(), "Cancel should close a pending launch")
            else:
                w.button("用可用项目新建")
                w.wait_for("开始压缩")
                w.shot("02-review")
                require(not list(root.glob("*.zip")), "Selection compressed before review")
                w.button("开始压缩")
                w.wait_for("查看结果")
                w.shot("03-finished")
        if action == "cancel":
            require(not list(root.glob("*.zip")), "Cancel created files")
    created = list(root.glob("*.zip"))
    require(len(created) == 1, "Unexpected number of archives")
    same_archive(created[0], {item.name: TEXT})
    require(item.read_bytes() == TEXT and not missing.exists(), "Source changed")
    result.update(cancelled_unchanged=True, confirmed_entries=1)


def open_created(exe, root, out, result):
    item = root/"日程.txt"
    item.write_bytes(TEXT)
    with launch(exe, ["--compress-files", item], root/"profile", out, result) as w:
        w.button("开始压缩")
        w.wait_for("查看结果")
        w.shot("01-progress")
        w.button("详情")
        w.button("打开新包")
        # Inspect only processes started in this private job. The child is
        # the same app in workbench mode, never an installed file association.
        def child():
            for pid in w.app.pids():
                if pid == w.app.pid:
                    continue
                peer = replace(w.app, pid=pid)
                if peer.windows():
                    return peer
            return None
        until(child, "No workspace window on the private desktop")
        app = child()
        require(app is not None, "Workspace disappeared")
        proc = win32api.OpenProcess(wc.SYNCHRONIZE | wc.PROCESS_QUERY_INFORMATION, False, app.pid)
        try:
            app = replace(app, process=proc)
            require(app.pid in w.app.pids(), "Child left private job")
            peer = Window(app, out, result.setdefault("workbench", {}))
            peer.wait_for(item.name, Access.ENTRY)
            peer.shot("02-archive")
            close(app, peer.hwnd)
            until(lambda: not app.alive(), "Workspace should close separately")
            require(app.exit_code() == 0, "Workspace exit")
            w.wait_for("查看结果")
        finally:
            proc.Close()
    same_archive(root/"日程.txt.zip", {item.name: TEXT})
    result.update(opened_in_workspace=True, input_unchanged=item.read_bytes() == TEXT)
    require(result["input_unchanged"], "Input changed")


def tool_lifetime(exe, root, out, result):
    with launch(exe, [], root/"profile", out, result, accept_exit=True) as w:
        w.button("设置")
        w.wheel(30)
        w.button("外部编辑器")
        app = w.app
        child = app.hwnd(predicate=lambda h: h != w.hwnd)
        ax = Access(app, child)
        ax.find("选择编辑器…")
        w.shot("01-settings")
        close(app, w.hwnd)
        until(lambda: app.windows() == [child], "Tool should survive workbench close")
        ax.find("选择编辑器…")
        capture(app, child, out/"02-editor.png", w.record, ax)
        close(app, child)
        until(lambda: not app.alive(), "Hidden process did not close with last window")
    result.update(editor_live_after_owner_close=True, normal_exit=True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in
                           (file_launch, partial, open_created, tool_lifetime)}))
