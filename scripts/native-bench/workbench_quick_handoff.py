"""Observe three independent keep-only invocations on one private desktop.

Use a fresh evidence/quick26-* directory for TEMP, TMP, TMPDIR and evidence.
No Explorer, associations, system input or clipboard. All ordinary inputs
are generated for this run. A password is sent only to the fixture builder.
"""
from __future__ import annotations

from contextlib import contextmanager
from dataclasses import replace
import hashlib
import json
import os
from pathlib import Path
import secrets
import subprocess
import time

import win32api
import win32con as wc
import win32event
import win32gui
import win32job
import win32process

from host import environment, private_app
from native_images import AB25_GUI, release_cli
from workbench import Access, ROOT, TEXT, Window, archive, main, require, until
from workbench_deep_session import reach
from workbench_vault import checked, protected


KEEP = "--quick-extract-keep"
PINS = {
    "qing-zip.exe": AB25_GUI,
    "obz.exe": "bc968781998d32a33131cdfd326e5e6e55f021a6081314b82495d616d48650da",
    "obz-worker.exe": "c0416cf143e429b8ce6db38c351371cfcef6db9c7287caccd1e23f61b2017252",
}


def proof(path):
    stat = path.stat()
    return [stat.st_dev, stat.st_ino, stat.st_mtime_ns, stat.st_size,
            hashlib.sha256(path.read_bytes()).hexdigest()]


@contextmanager
def another(owner, sample, out, result):
    app = owner.app
    app.check(owner.hwnd)
    inputs = app.profile.parent / "inputs"
    allowed = [inputs / name for name in ("A.7z", "B.zip", "C.zip")]
    allowed.extend(inputs / team / "收件箱" / "B.zip" for team in ("北京", "上海"))
    require(sample in allowed and sample.resolve(strict=True) == sample,
            "Unexpected additional launch")
    args = subprocess.list2cmdline([str(app.exe), KEEP, str(sample)])
    env = environment(app.profile, False, {})
    startup = win32process.STARTUPINFO()
    startup.lpDesktop = owner.record["desktop"]
    require(startup.lpDesktop.startswith("QzBench"), "Expected an owned private desktop")
    start = time.perf_counter()
    process, thread, pid, _ = win32process.CreateProcess(
        str(app.exe), args, None, None, False, wc.CREATE_UNICODE_ENVIRONMENT | wc.CREATE_SUSPENDED,
        env, str(app.profile), startup)
    run = dict(pid=pid, desktop=startup.lpDesktop, sample=sample.name)
    result["runs"].append(run)
    try:
        try:
            win32job.AssignProcessToJobObject(app.job, process)
        except Exception:
            win32api.TerminateProcess(process, 1)
            raise
        win32process.ResumeThread(thread)
        other = replace(app, process=process, pid=pid, start=start)
        until(lambda: not other.alive() or other.windows(), "Missing private secondary window")
        child = Window(other, out, run) if other.alive() else None
        run["window_created"] = child is not None
        yield child
        if other.alive():
            other.check(child.hwnd)
            win32gui.PostMessage(child.hwnd, wc.WM_CLOSE, 0, 0)
        require(win32event.WaitForSingleObject(process, 10000) == win32event.WAIT_OBJECT_0,
                "Secondary process did not close")
        run["exit"] = other.exit_code()
        require(run["exit"] == 0, "Secondary process did not exit cleanly")
    finally:
        thread.Close()
        process.Close()


def pending(w):
    names = {node.name for node in w.ax.snapshot()}
    return next((t for t in ("继续深度解压", "需要密码") if t in names), None)


def cancel(w, label):
    if pending(w) == "继续深度解压":
        reach(w, "结束会话", Access.BUTTON)
        w.wait_for("结束深度解压")
        w.button("结束会话", Access.BUTTON)
        w.wait_for("会话已结束；原压缩包和恢复目录已保留。")
    else:
        w.key(wc.VK_ESCAPE)
        w.absent("需要密码")
    w.shot(label)


def fixtures(exe, root, result, *, frozen=False):
    cli = release_cli(exe, frozen=frozen)
    samples, profile, builder = root / "inputs", root / "profile", root / "builder"
    samples.mkdir()
    first, second, original = samples / "A.7z", samples / "B.zip", root / "private.txt"
    original.write_bytes(TEXT)
    known = secrets.token_hex(16)
    proc = subprocess.run([cli, "create", first, original, "--format", "7z",
                           "--header-encryption", "--password-stdin"],
                          input=(known + "\n").encode(), capture_output=True, timeout=45, cwd=root,
                          env=environment(builder, False, {}), creationflags=subprocess.CREATE_NO_WINDOW)
    require(proc.returncode == 0 and first.is_file() and known.encode() not in proc.stdout + proc.stderr,
            "Cannot create private 7z")
    checked(builder, known, False)
    second.write_bytes(archive({"plain.txt": TEXT}))
    before = {p.name: proof(p) for p in (first, second, original)}
    primary = dict(sample=first.name)
    result.update(runs=[primary], verb=KEEP, before=before, shared_profile=True)
    return samples, profile, first, second, original, known, before, primary


def sequential(exe, root, out, result):
    area = root.parent
    require(area.parent == (ROOT / "evidence").resolve() and area.name.startswith("quick26-")
            and out.parent.parent == area and root.name.startswith("qing-native-")
            and not any(root.iterdir()) and all(Path(os.environ[k]).resolve() == area
                                                for k in ("TMP", "TEMP", "TMPDIR")),
            "Require a fresh private quick26 evidence directory")
    require(exe.parent == (ROOT / "dist/ab-workbench-25/qing-zip-0.20.0-portable").resolve()
            and all(proof(exe.with_name(name))[-1] == value for name, value in PINS.items()),
            "Expected trusted AB25 media")
    samples, profile, first, second, original, known, before, primary = fixtures(exe, root, result, frozen=True)
    with private_app(exe, [KEEP, first], profile, primary) as app:
        a = Window(app, out, primary)
        until(lambda: pending(a), "A did not request a password")
        a.wait_for("密码", Access.EDIT)
        a.shot("01-wait")
        with another(a, second, out, result) as b:
            if b:
                b.wait_for("查看结果")
                b.shot("02-plain")
            with another(a, first, out, result) as repeat:
                if repeat:
                    until(lambda: pending(repeat), "Duplicate did not request a password")
                    repeat.wait_for("密码", Access.EDIT)
                    repeat.shot("03-repeat")
                outputs = list(samples.rglob("plain.txt"))
                require(len(outputs) <= 1 and all(p.read_bytes() == TEXT for p in outputs),
                        "Incorrect B output")
                result.update(windows=sum(len(w.app.windows()) for w in (a, b, repeat) if w),
                              pids=app.pids(), first_prompt=pending(a),
                              repeated_prompt=pending(repeat) if repeat else None,
                              plain_before_cancel=[p.relative_to(samples).as_posix() for p in outputs])
                require(pending(a), "First prompt vanished")
                if repeat:
                    cancel(repeat, "04-repeat-cancel")
            require(pending(a), "Cancelling the duplicate dismissed the first prompt")
            a.shot("05-still-waiting")
        cancel(a, "06-cancel")
    checked(profile, known, False)
    require(before == {p.name: proof(p) for p in (first, second, original)}, "Source changed")
    require(not list(samples.rglob("private.txt")), "Cancelled A produced private output")
    require(known not in json.dumps(result), "Unexpected credential in receipt")
    result.update(originals_intact=True, cancelled_without_extracting=True,
                  independent_windows=result["windows"] == 3, password_persisted=False)


if __name__ == "__main__":
    raise SystemExit(main({"sequential": protected(sequential)}))
