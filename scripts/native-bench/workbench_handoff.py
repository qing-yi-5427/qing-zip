"""Forward ordinary ZIPs while a read-only selection sheet is active.

All clients use the same private desktop, Job, profile, binary and disposable
test data. No shell verb, system picker, clipboard, registry or editor.
"""
from __future__ import annotations

import hashlib
import subprocess
import time

import win32con as wc
import win32event
import win32job
import win32process

from browser import title, zip_file
from host import environment, require
from workbench import Access, archive, launch, main, same_archive, until


def client(w, cwd, args):
    """Use the sender's working directory, never the primary's directory."""
    app = w.app
    app.check(w.hwnd)
    env = environment(app.profile, False, None)
    require(env["QING_ZIP_ISOLATED"] == "1" and cwd.parent == app.profile.parent,
            "Client must share the disposable primary profile")
    startup = win32process.STARTUPINFO()
    startup.lpDesktop = w.record["desktop"]
    require(startup.lpDesktop.startswith("QzBench"), "Expected an owned desktop")
    command = subprocess.list2cmdline([str(app.exe), *args])
    process, thread, pid, _ = win32process.CreateProcess(
        str(app.exe), command, None, None, False,
        wc.CREATE_UNICODE_ENVIRONMENT | wc.CREATE_SUSPENDED, env, str(cwd), startup)
    try:
        win32job.AssignProcessToJobObject(app.job, process)
        win32process.ResumeThread(thread)
        require(win32event.WaitForSingleObject(process, 5000) == win32event.WAIT_OBJECT_0,
                "Second launch did not hand off while the sheet was open")
        code = win32process.GetExitCodeProcess(process)
        w.record.setdefault("handoffs", []).append(dict(pid=pid, arguments=len(args), exit=code))
        require(code == 0, f"Second launch failed with {code}")
    finally:
        if win32event.WaitForSingleObject(process, 0) == win32event.WAIT_TIMEOUT:
            win32process.TerminateProcess(process, 1)
            win32event.WaitForSingleObject(process, 5000)
        thread.Close()
        process.Close()
    # The acknowledgement means queue admission. Observe the original sheet
    # through several UIA round trips before completing the selection.
    for _ in range(4):
        time.sleep(.08)
        require(w.wait_for("名称模式", Access.EDIT).focus, "Handoff took the user's focus")
        require(not any(i.role == Access.ENTRY for i in w.ax.snapshot()),
                "The pending archive replaced the modal sheet")


def selection_sheet(w, name):
    w.button(name, Access.ENTRY)
    w.button("选中项的更多操作", Access.BUTTON)
    w.button("更多选择", Access.MENU)
    w.button("按名称选择…", Access.MENU)
    require(w.wait_for("名称模式", Access.EDIT).focus, "Selection field was not focused")


def tabs(w, expected):
    actual = [item.name for item in w.ax.snapshot() if item.role == Access.TAB]
    require(actual == expected, f"Unexpected tabs or duplicate handoff: {actual}")


def inventory(paths):
    return [
        dict(name=p.name, identity=p.stat().st_ino, modified=p.stat().st_mtime_ns,
             sha256=hashlib.sha256(p.read_bytes()).hexdigest())
        for p in paths
    ]


def review(exe, root, out, record):
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Expected an isolated native build")
    sender = root / "投递 文件"
    sender.mkdir()
    samples = {
        root / "首包.zip": {"first.txt": b"starting tab", "second.txt": b"selection"},
        sender / "新归档.zip": {"next.txt": b"next item"},
        sender / "再次投递.zip": {"third.txt": b"another item"},
    }
    for sample, entries in samples.items():
        with sample.open("xb") as stream:
            stream.write(archive(entries))
    first, second, third = samples

    record["inputs"] = inventory(samples)
    with launch(exe, [first], root / "profile", out, record) as w:
        selection_sheet(w, "first.txt")
        client(w, sender, [second.name, second.name])
        w.shot("01-pending")
        w.button("应用", Access.BUTTON)
        w.wait_for("next.txt", Access.ENTRY)
        tabs(w, [first.name, second.name])
        w.shot("02-resumed")

        selection_sheet(w, "next.txt")
        client(w, sender, [""])
        w.submit()
        w.wait_for("部分来源未能处理")
        w.shot("03-invalid")
        w.key(wc.VK_ESCAPE)
        w.wait_for("next.txt", Access.ENTRY)
        tabs(w, [first.name, second.name])

        selection_sheet(w, "next.txt")
        client(w, sender, [third.name])
        w.key(wc.VK_ESCAPE)
        w.wait_for("third.txt", Access.ENTRY)
        tabs(w, [first.name, second.name, third.name])
        w.shot("04-dismissed")
    require(inventory(samples) == record["inputs"], "A handoff changed an input")
    for path, contents in samples.items():
        same_archive(path, contents)
    record["unchanged"] = True


def duplicate_failure(exe, root, out, record):
    """A failed list leaves a task for every actual read, unlike a reused tab."""
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Expected an isolated native build")
    sender = root / "重复投递"
    sender.mkdir()
    first = zip_file(root, "首包.zip", {"start.txt": b"start"})
    bad = sender / "无法读取.zip"
    with bad.open("xb") as stream:
        stream.write(b"ordinary file, not a ZIP")
    second = zip_file(sender, "乙.zip", {"second.txt": b"second"})
    third = zip_file(sender, "丙.zip", {"third.txt": b"third"})
    inputs = [first, bad, second, third]
    record["inputs"] = inventory(inputs)
    label = "打开  ·  " + bad.name
    # The bottom status button reports the last failure too, without elapsed time.
    failed = label + "  ·  失败  ·  "

    def failures(w, shot):
        w.button("任务", Access.BUTTON)
        until(lambda: any(i.name.startswith(failed) for i in w.ax.snapshot()),
              "Missing failed listing for the broken ZIP")
        w.shot(shot)
        snapshot = w.ax.snapshot()
        rows = [i.name for i in snapshot if i.name.startswith(failed)]
        details = [i for i in snapshot if i.role == Access.BUTTON and
                   i.name in ("详情", "详情  ·  " + label)]
        require(rows and len(rows) == len(details), "Failed rows and detail actions disagree")
        record.setdefault("failed_rows", []).append(rows)
        return len(rows)

    with launch(exe, [first], root / "profile", out, record) as w:
        selection_sheet(w, "start.txt")
        client(w, sender, [bad.name, second.name])
        client(w, sender, [bad.name, third.name])
        w.shot("01-pending")
        w.button("应用", Access.BUTTON)
        w.wait_for("重试", Access.BUTTON)
        w.shot("02-failed")
        w.key(wc.VK_ESCAPE)
        w.wait_for("third.txt", Access.ENTRY)
        title(w, third.name)
        tabs(w, [first.name, second.name, third.name])
        record["pending_reads"] = failures(w, "03-tasks")

        # A later request for the same failed input must perform another read.
        w.button(third.name, Access.BUTTON)
        selection_sheet(w, "third.txt")
        client(w, sender, [bad.name])
        w.key(wc.VK_ESCAPE)
        w.wait_for("重试", Access.BUTTON)
        w.key(wc.VK_ESCAPE)
        w.wait_for("third.txt", Access.ENTRY)
        tabs(w, [first.name, second.name, third.name])
        record["after_retry"] = failures(w, "04-retried")
    require(inventory(inputs) == record["inputs"], "A failed listing changed an input")
    record["unchanged"] = True
    counts = record["pending_reads"], record["after_retry"]
    require(counts == (1, 2), f"Expected one pending read plus one explicit retry, got {counts}")


def duplicate_focus(exe, root, out, record):
    """Coalescing preserves FIFO order while the newest request owns focus."""
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Expected an isolated native build")
    sender = root / "跨批次选择"
    sender.mkdir()
    first = zip_file(root, "首包.zip", {"start.txt": b"start"})
    a = zip_file(sender, "甲.zip", {"active.txt": b"active"})
    b = zip_file(sender, "乙.zip", {"other.txt": b"other"})
    inputs = [first, a, b]
    record["inputs"] = inventory(inputs)
    with launch(exe, [first], root / "profile", out, record) as w:
        selection_sheet(w, "start.txt")
        client(w, sender, [a.name, b.name])
        client(w, sender, [a.name])
        w.button("应用", Access.BUTTON)
        w.wait_for(b.name, Access.TAB)
        w.wait_for("active.txt", Access.ENTRY)
        title(w, a.name)
        tabs(w, [first.name, a.name, b.name])
        record["active"] = a.name
        w.shot("01-focus")

        # A second activation of A can look identical but moves it above B.
        w.button("最近打开", Access.BUTTON)
        prefix = "从记录中移除  ·  "
        w.wait_for(prefix + first.name, Access.BUTTON)
        rows = sorted((i.rect[1], i.name.removeprefix(prefix)) for i in w.ax.snapshot()
                      if i.role == Access.BUTTON and i.name.startswith(prefix))
        record["recent"] = [name for _, name in rows]
        w.shot("02-recent")
    require(inventory(inputs) == record["inputs"], "Selecting the pending tab changed an input")
    record["unchanged"] = True
    require(record["recent"] == [b.name, a.name, first.name],
            f"Unexpected duplicate activation in Recents: {record['recent']}")


if __name__ == "__main__":
    raise SystemExit(main({"review": review, "duplicate_failure": duplicate_failure,
                           "duplicate_focus": duplicate_focus}))
