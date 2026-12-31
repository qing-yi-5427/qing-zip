"""Exercise two copies of qing-zip sharing one isolated Windows profile."""
from contextlib import contextmanager
from dataclasses import replace
import hashlib
import shutil
import subprocess
import time

import win32api
import win32con as wc
import win32event
import win32gui
import win32job
import win32process

from PIL import Image
from creation_controls import read_prefs, seed
from host import environment
from workbench import Access, TEXT, Window, archive, launch, main, require, until


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


@contextmanager
def peer(owner, root, result):
    """Join only the owner's private desktop and kill-on-close Job. A different
    image path gives a distinct instance while sharing the same test profile."""
    owner.app.check(owner.hwnd)
    app = owner.app
    require(app.profile.parent == root and app.exe.name == "qing-zip.exe", "Unexpected owner")
    copy = root/"第二份程序"
    copy.mkdir()
    for filename in ("qing-zip.exe", "qzip.exe", "qzip-worker.exe"):
        original = app.exe.parent/filename
        shutil.copyfile(original, copy/filename)
        require(digest(copy/filename) == digest(original), "Different test images")
    shutil.copytree(app.exe.parent/"runtime", copy/"runtime", copy_function=shutil.copyfile)
    exe = copy/app.exe.name
    startup = win32process.STARTUPINFO()
    startup.lpDesktop = owner.record["desktop"]
    flags = wc.CREATE_UNICODE_ENVIRONMENT | wc.CREATE_SUSPENDED
    start = time.perf_counter()
    proc, thread, pid, _ = win32process.CreateProcess(
        str(exe), subprocess.list2cmdline([str(exe)]), None, None, False, flags,
        environment(app.profile, False, {}), str(app.profile), startup)
    try:
        try:
            win32job.AssignProcessToJobObject(app.job, proc)
        except Exception:
            win32api.TerminateProcess(proc, 1)
            raise
        proof = dict(pid=pid, sha256=digest(exe))
        owner.record.setdefault("secondary", []).append(proof)
        win32process.ResumeThread(thread)
        other = replace(app, exe=exe, pid=pid, process=proc, start=start)
        require(pid != app.pid and {pid, app.pid} <= set(app.pids()), "Job changed")
        record = result["workbench"] = dict(pid=pid)
        w = Window(other, owner.out, record)
        w.wait_for("打开压缩包", Access.BUTTON)
        yield w
        other.check(w.hwnd)
        win32gui.PostMessage(w.hwnd, wc.WM_CLOSE, 0, 0)
        require(win32event.WaitForSingleObject(proc, 10000) == win32event.WAIT_OBJECT_0,
                "Other workspace did not close")
        proof.update(exit=other.exit_code())
        require(proof["exit"] == 0 and pid not in app.pids(), "Other workspace exit")
    finally:
        thread.Close()
        proc.Close()


def shared(exe, root, out, result):
    profile = root/"profile"
    old = root/"旧稿.zip"
    sample = root/"交付资料.zip"
    originals = {old: archive({"old.txt": TEXT}), sample: archive({"清单.md": TEXT})}
    for path, payload in originals.items():
        path.write_bytes(payload)
    seed(profile, theme="light", density="relaxed", recent=[str(sample), str(old)])
    with launch(exe, [], profile, out, result) as first:
        first.wait_for(sample.name)
        with peer(first, root, result) as second:
            second.wait_for(sample.name)
            second.shot("01-peer")
            first.button("深色模式", Access.BUTTON)
            first.button("最近打开", Access.BUTTON)
            first.button("清空记录", Access.BUTTON)
            first.button("清空", Access.BUTTON)
            first.absent(old.name)
            first.shot("02-cleared")
            until(lambda: read_prefs(profile).get("recent") == [], "History not cleared")
            require(read_prefs(profile)["theme"] == "dark", "First theme not saved")
            second.button("设置", Access.BUTTON)
            second.button("紧凑", Access.BUTTON)
            until(lambda: read_prefs(profile).get("density") == "compact", "Density not saved")
            second.shot("03-peer-settings")
            state = read_prefs(profile)
            result["peerSave"] = dict(theme=state["theme"], density=state["density"],
                                      recent=len(state["recent"]))
            require(state["theme"] == "dark" and state["recent"] == [],
                    "A stale view reset the theme or restored cleared history")
            second.button("主页", Access.BUTTON)
            second.button(sample.name)
            second.wait_for("清单.md", Access.ENTRY)
            second.shot("04-peer-open")
        # A later save in the other direction should not undo density or MRU.
        first.button("设置", Access.BUTTON)
        first.button("显示状态栏")
        first.shot("05-first-settings")
    state = read_prefs(profile)
    require(state["theme"] == "dark" and state["density"] == "compact" and not state["status"],
            "Unrelated settings lost after exit")
    require(state["recent"] == [str(sample)], "Unexpected final recent entries")
    with launch(exe, [], profile, out, result) as reopened:
        # The title bar button is named after its next action (dark -> system).
        reopened.wait_for("跟随系统", Access.BUTTON)
        reopened.wait_for(sample.name)
        reopened.absent(old.name)
        shot = reopened.shot("06-restored")
        with Image.open(out/shot["image"]) as image:
            surface = image.convert("RGB").getpixel((image.width//2, image.height//5))
            require(max(surface) < 100, f"Dark home surface not restored: {surface}")
            result["surface"] = surface
    require(all(path.read_bytes() == data for path, data in originals.items()), "Archive changed")
    result.update(verifiedRestart=True, originalsUnchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({"shared": shared}))
