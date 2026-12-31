"""Explicit stop and abnormal termination of a disposable private batch.

The interrupted run is a separate, non-zero exit record. Termination requires
the exact process handle, PID, profile, temporary directory and private Job
returned by host.private_app for the current scenario. No user process search.
"""
from __future__ import annotations

import ctypes as c
from ctypes import wintypes
import hashlib
import json
from pathlib import Path
import tempfile

import win32job

from host import environment, private_app
from workbench import Window, archive, launch, main, require, same_tree, until
from workbench_batch import Batch, batch, generate, unchanged


def journal(profile):
    return profile/"local/qing-zip/BatchResume/pending.json"


def prepare(root):
    originals = generate(root, 3)
    path = next(iter(originals))
    members = {f"file-{i:04d}.txt": (f"recovery-{i}\n"*10).encode("ascii") for i in range(600)}
    originals[path] = archive(members)
    path.write_bytes(originals[path])
    return originals, members


def start(b, originals, profile):
    for path in originals:
        b.add(path)
    b.button("批量解压")
    xy = b.ax.point("开始解压")
    b.input.click(*xy)
    pending = journal(profile)
    until(lambda: pending.is_file() and len(pending.read_bytes().splitlines()) > 1,
          "First item was not admitted", 8)
    header, admitted = pending.read_bytes().splitlines()
    require(json.loads(header)["version"] == 2 and json.loads(admitted)["index"] == 0,
            "Expected the durable first admission")


def resume(b, profile, root, interrupted):
    saved = journal(profile)
    b.wait_for("继续 2 项")
    status = "曾中断" if interrupted else "已完成"
    require(any("alpha.zip" in r and status in r for r in b.rows()), "Prior status missing")
    require(sum("未开始" in r for r in b.rows()) == 2, "Unknown start status")
    if interrupted:
        b.wait_for(f"待核对的保存位置  {root/'1-alpha'}")
    b.shot("03-recovered")
    b.button("继续 2 项")
    b.wait_for("确认继续")
    b.shot("04-recheck")
    b.button("返回")
    require(saved.is_file() and not (root/"2-beta").exists(), "Back admitted an item")
    b.button("继续 2 项")
    b.button("确认继续")
    b.wait_for("新批次")
    b.shot("05-done")
    require(not saved.exists(), "Successful tail left a pending journal")
    same_tree(root/"2-beta", {"beta.txt": b"B"*31})
    same_tree(root/"3-gamma", {"gamma.txt": b"C"*32})
    require(any("alpha.zip" in r and status in r for r in b.rows()), "Earlier item was repeated")


def stopped(exe, root, out, result):
    profile = root/"profile"
    originals, members = prepare(root)
    with launch(exe, [], profile, out, result) as w, batch(w) as b:
        start(b, originals, profile)
        b.button("完成当前项后停止")
        b.shot("01-stopping", .04)
        b.wait_for("继续 2 项")
        b.shot("02-stopped")
    record = json.loads(journal(profile).read_bytes())
    state = [row["status"] for row in record["plan"]["entries"]]
    require(record["version"] == 1 and state == ["complete", "pending", "pending"],
            "Unexpected stopped plan")
    same_tree(root/"1-alpha", members)
    sentinel = root/"1-alpha/file-0000.txt"
    sentinel.write_bytes(b"changed after pause")
    members[sentinel.name] = sentinel.read_bytes()
    with launch(exe, [], profile, out, result) as w, batch(w) as b:
        resume(b, profile, root, False)
    same_tree(root/"1-alpha", members)
    unchanged(result, originals)
    result.update(stopped_plan=state, unchanged_completed=len(members), resumed=2)


def cancelled(exe, root, out, result):
    profile = root/"profile"
    saved = journal(profile)
    originals, members = prepare(root)
    with launch(exe, [], profile, out, result) as w, batch(w) as b:
        start(b, originals, profile)
        b.button("取消")
        b.wait_for("继续 2 项")
        require(any("alpha.zip" in row and "已取消" in row for row in b.rows()),
                "Active item was not reported as cancelled")
        b.shot("01-cancelled")
        prior = root/"1-alpha"
        before = {p.name: p.read_bytes() for p in prior.glob("*") if p.is_file()}
        require(before.items() <= members.items(), "Unexpected output after cancellation")
        snapshot = saved.read_bytes()
        b.button("放弃批次")
        b.wait_for("放弃此批次")
        b.shot("02-confirm")
        b.button("返回")
        b.wait_for("继续 2 项")
        require(saved.read_bytes() == snapshot, "Back changed the pending journal")
        b.button("放弃批次")
        b.button("放弃此批次")
        b.wait_for("新批次")
        require(not saved.exists(), "Discard left the pending journal")
        b.shot("03-discarded")
    require(not (root/"2-beta").exists() and not (root/"3-gamma").exists(),
            "Unstarted siblings were written")
    if prior.exists() or before:
        same_tree(prior, before)
    unchanged(result, originals)
    result.update(cancelled=1, never_started=2, retained_outputs=len(before), discarded=True)


class InterruptedRun(Exception):
    """An intentional non-zero exit must never pass the normal-close gate."""


def interrupt(app, exe, root, profile, record):
    require(root.parent == Path(tempfile.gettempdir()).resolve()
            and root.name.startswith("qing-native-") and root.resolve() == root
            and profile == root/"profile" and profile.resolve() == app.profile,
            "Unexpected test profile")
    app.check(app.hwnd())
    kernel = c.WinDLL("kernel32", use_last_error=True)
    pid = kernel.GetProcessId
    pid.argtypes, pid.restype = [wintypes.HANDLE], wintypes.DWORD
    owned = app.pids()
    require(app.pid == record["pid"] == pid(int(app.process)) and app.pid in owned
            and app.exe == exe and exe.name == "qing-zip.exe" and app.alive(),
            "Private Job owner changed")
    record.update(intent="simulate-after-first-admission", private_pids=owned)
    code = 79
    win32job.TerminateJobObject(app.job, code)
    until(lambda: not app.alive() and not app.pids(), "Test Job still contains processes", 8)
    record.update(exit=app.exit_code(), children_after_grace=app.pids(), accounting=app.accounting())
    require(record["exit"] == code, "Unexpected termination code")
    raise InterruptedRun()


def interrupted(exe, root, out, result):
    profile = root/"profile"
    originals, _ = prepare(root)
    record = result["interrupted_run"] = {}
    try:
        with private_app(exe, [], profile, record) as app:
            w = Window(app, out, record)
            w.button("批量处理")
            b = Batch(w)
            start(b, originals, profile)
            interrupt(app, exe, root, profile, record)
    except InterruptedRun:
        pass
    else:
        raise AssertionError("Missing controlled interruption")
    saved = journal(profile).read_bytes()
    require(len(saved.splitlines()) == 2 and json.loads(saved.splitlines()[1])["index"] == 0,
            "Wrong interruption point")
    prior = root/"1-alpha"
    prior.mkdir(exist_ok=True)
    sentinel = prior/"file-0000.txt"
    sentinel.write_bytes(b"untouched interrupted output")
    before = {p.name: p.read_bytes() for p in prior.iterdir() if p.is_file()}
    require(not (root/"2-beta").exists(), "Unstarted sibling was written before resume")
    with launch(exe, [], profile, out, result) as w:
        w.button("任务")
        w.button("主页")
        w.button("任务")
        label = "查看中断批次  ·  1 项曾中断，2 项未开始"
        w.wait_for(label)
        w.shot("02-history")
        with batch(w, label) as b:
            resume(b, profile, root, True)
        w.wait_for("查看上次批量处理结果")
        w.absent(label)
        w.shot("06-cleared")
    same_tree(prior, before)
    unchanged(result, originals)
    result.update(interrupted=1, interrupted_outputs_preserved=len(before), resumed=2,
                  journal_sha256=hashlib.sha256(saved).hexdigest())


def damaged(exe, root, out, result):
    profile = root/"profile"
    environment(profile.resolve(), False, {})
    saved = journal(profile)
    saved.parent.mkdir(parents=True)
    broken = b'{"version":2,"revision":"fixture","plan":'
    saved.write_bytes(broken)
    with launch(exe, [], profile, out, result) as w:
        w.button("任务")
        with batch(w, "备份损坏的批次记录…") as b:
            b.wait_for("备份损坏记录")
            b.shot("01-damaged")
            require(saved.read_bytes() == broken, "Opening the form changed the record")
            b.button("备份损坏记录")
            until(lambda: not saved.exists(), "Damaged record was not backed up")
            b.shot("02-backed-up")
        w.absent("备份损坏的批次记录…")
    backups = list(saved.parent.glob("damaged-*.json"))
    require(len(backups) == 1 and backups[0].read_bytes() == broken, "Damaged journal bytes changed")
    unknown = b'{"version":42,"future":"retain"}'
    saved.write_bytes(unknown)
    with launch(exe, [], profile, out, result) as w, batch(w) as b:
        b.wait_for("重新读取")
        b.absent("备份损坏记录")
        b.shot("03-unknown")
        b.button("重新读取")
        b.wait_for("重新读取")
    require(saved.read_bytes() == unknown and backups[0].read_bytes() == broken,
            "Unknown version displaced an existing record")
    result.update(backup_sha256=hashlib.sha256(broken).hexdigest(), future_version_retained=True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in
                           (stopped, cancelled, interrupted, damaged)}))
