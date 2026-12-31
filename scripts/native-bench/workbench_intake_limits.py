"""Exercise open limits, recent actions and mixed intake in private workspaces.

For the packaged program select --cases limits recent. The separate mixed case
requires build_drop_fixture.py's verified, test-only GPUI drop target. It never
uses an external drag source, the clipboard or a Windows file picker.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import subprocess

import win32con as wc

from host import environment
from workbench import Access, ROOT, archive, launch, main, require, until


def inputs(exe, root):
    """Use host.private_app's marked profile as the relative launch directory."""
    require(root.parent.is_relative_to(ROOT / "evidence")
            and all(Path(os.environ[k]).resolve(strict=True) == root.parent
                    for k in ("TEMP", "TMP", "TMPDIR")), "Expected a private evidence temp root")
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Expected native isolation support")
    profile = root / "profile"
    env = environment(profile, False, None)
    require(env["QING_ZIP_ISOLATED"] == "1"
            and Path(env["LOCALAPPDATA"]) == profile / "local"
            and Path(env["APPDATA"]) == profile / "roaming"
            and Path(env["TEMP"]) == profile / "temp", "Expected a private native profile")
    folder = profile / "inputs"
    folder.mkdir()
    return folder


def write(path, data):
    with path.open("xb") as stream:
        stream.write(data)
    return path


def inventory(folder):
    """Detect extra, replaced or modified inputs. Keep 1025 paths out of the log."""
    rows = []
    for path in sorted(folder.iterdir()):
        stat = path.stat()
        rows.append((path.name, stat.st_dev, stat.st_ino, stat.st_size, stat.st_mtime_ns,
                     hashlib.sha256(path.read_bytes()).hexdigest()))
    return hashlib.sha256(json.dumps(rows).encode()).hexdigest()


def history(profile, expected, *, may_be_absent=False):
    settings = profile / "local/qing-zip/native/settings-v1.json"
    if may_be_absent and not settings.exists():
        require(not expected, "Expected a persisted recent history")
        return
    saved = json.loads(settings.read_text("utf8"))["preferences"]["recent"]
    require(saved == list(map(str, expected)), f"Wrong recent items or order: {saved[:15]}")


def tabs(w, expected):
    names = [path.name for path in expected]
    until(lambda: [i.name for i in w.ax.snapshot() if i.role == Access.TAB] == names,
          f"Expected exactly these tabs in order: {names}")


def limits(exe, root, out, result):
    """Two bookends around one REV family exercise 1024 unique arguments cheaply."""
    folder = inputs(exe, root)
    profile = folder.parent
    first = write(folder / "首 包.zip", archive({"first.txt": b"first"}))
    # Only the names matter. All members lead to one review sheet which we
    # cancel without starting recovery. No 1024-worker burst on a passing run.
    family = [write(folder / f"q.part{i}.rev", str(i).encode()) for i in range(1, 1023)]
    last = write(folder / "末 包.zip", archive({"last.txt": b"last"}))
    extra = write(folder / "超额.zip", archive({"extra.txt": b"extra"}))
    files = [first, *family, last, extra]
    require(len(set(files)) == 1025 and set(folder.iterdir()) == set(files),
            "Need 1025 distinct ordinary files")
    before = result["inputs_sha256"] = inventory(folder)
    args = [str(p.relative_to(profile)) for p in files]
    for count in (1025, 1024):
        command = subprocess.list2cmdline([str(exe), *args[:count]])
        units = len(command.encode("utf-16-le")) // 2 + 1
        require(units <= 32767, "Fixture command exceeds CreateProcessW limit")
        result.setdefault("utf16_units_with_nul", {})[str(count)] = units

    with launch(exe, args, profile, out, result) as w:
        w.wait_for("无法开始操作")
        w.wait_for("每次最多打开 1024 个压缩包。未打开本次选择，请分批重试。")
        w.shot("01-rejected")
        w.key(wc.VK_ESCAPE)
        w.wait_for("打开压缩包", Access.BUTTON)
        w.absent("开始恢复")
        tabs(w, [])
        w.shot("02-no-prefix")
    history(profile, [], may_be_absent=True)
    require(inventory(folder) == before, "Rejected selection changed inputs")

    with launch(exe, args[:-1], profile, out, result) as w:
        w.wait_for("开始恢复", Access.BUTTON)
        w.wait_for("RAR 或 REV", Access.EDIT)
        w.shot("03-review-only")
        w.key(wc.VK_ESCAPE)
        w.wait_for("last.txt", Access.ENTRY)
        tabs(w, [first, last])
        w.shot("04-last-item")
    history(profile, [last, first])
    require(inventory(folder) == before, "Boundary intake changed inputs")
    result.update(rejected=1025, opened_prefix=False, accepted=1024, review_members=len(family),
                  recovery_started=False, opened=[first.name, last.name], inputs_unchanged=True)


def recent(exe, root, out, result):
    from workbench_sessions import context

    folder = inputs(exe, root)
    profile = folder.parent
    files = [write(folder / f"{letter}.zip", archive({f"{letter}.txt": letter.encode()}))
             for letter in "ABC"]
    before = result["inputs_sha256"] = inventory(folder)
    with launch(exe, files, profile, out, result) as w:
        w.wait_for("C.txt", Access.ENTRY)
        tabs(w, files)
        w.shot("01-open")
    history(profile, files[::-1])

    remaining = [files[2], files[0]]
    with launch(exe, [], profile, out, result) as w:
        w.button("最近打开", Access.BUTTON)
        w.wait_for("清空记录", Access.BUTTON)
        for path in files:
            w.wait_for(path.name, Access.BUTTON)
        context(w, files[1].name, Access.BUTTON)
        w.wait_for("从记录中移除", Access.MENU)
        w.shot("02-remove-menu")
        w.button("从记录中移除", Access.MENU)
        w.absent(files[1].name)
        for path in remaining:
            w.wait_for(path.name, Access.BUTTON)
        tabs(w, [])
        w.shot("03-removed")
        w.button("清空记录", Access.BUTTON)
        w.wait_for("仅清空此应用的历史记录，原文件仍会保留。")
        w.key(wc.VK_ESCAPE)
        w.wait_for("清空记录", Access.BUTTON)
        for path in remaining:
            w.wait_for(path.name, Access.BUTTON)
        w.shot("04-cancelled")
    history(profile, remaining)
    require(inventory(folder) == before, "Removing one record changed an archive")

    with launch(exe, [], profile, out, result) as w:
        w.button("最近打开", Access.BUTTON)
        w.wait_for("清空记录", Access.BUTTON)
        for path in remaining:
            w.wait_for(path.name, Access.BUTTON)
        w.absent(files[1].name)
        w.shot("05-after-restart")
        w.button("清空记录", Access.BUTTON)
        w.wait_for("清空最近打开的记录")
        w.shot("06-confirm")
        w.button("清空", Access.BUTTON)
        w.absent("清空最近打开的记录")
        w.wait_for("最近打开", Access.BUTTON)
        w.absent("清空记录")
        for path in files:
            w.absent(path.name)
        w.shot("07-cleared")
    history(profile, [])
    with launch(exe, [], profile, out, result) as w:
        w.wait_for("打开压缩包", Access.BUTTON)
        w.absent("全部记录")
        w.button("最近打开", Access.BUTTON)
        w.absent("打开压缩包")
        w.absent("清空记录")
        for path in files:
            w.absent(path.name)
        tabs(w, [])
        w.shot("08-empty-restart")
    history(profile, [])
    require(inventory(folder) == before, "Clearing history changed an archive")
    result.update(removal=files[1].name, retained=[p.name for p in remaining],
                  cancel_preserved=True, cleared_on_restart=True, inputs_unchanged=True)


def mixed(exe, root, out, result):
    """Submit all three routes once. Review both draft windows, start no writes."""
    from workbench_batch import Batch
    from workbench_drop import drop, launch as fixture_launch

    folder = inputs(exe, root)
    note = write(folder / "说明.txt", b"ordinary document")
    book = write(folder / "手册.zip", archive({"首页.txt": b"read only"}))
    nested = write(folder / "套件.zip", archive({"内部.zip": archive({"内页.txt": b"nested"})}))
    before = result["inputs_sha256"] = inventory(folder)
    # fixture_launch verifies the instrumented source tree and binary manifest
    # before opening any window. Never send a fixture message to a release exe.
    with fixture_launch(exe, [], folder.parent, out, result) as w:
        w.wait_for("打开压缩包", Access.BUTTON)
        drop(w, [note.name, book.name, nested.name])
        labels = [f"{verb}    {path.name}" for verb, path in
                  (("压缩", note), ("打开", book), ("深度解压", nested))]
        positions = [w.wait_for(label).rect[1] for label in labels]
        require(positions[0] < positions[1] < positions[2], "Reordered intake rows")
        w.shot("01-routes")
        w.button("继续", Access.BUTTON)
        batch = Batch(w)
        try:
            batch.wait_for("批量处理    1 项")
            batch.wait_for("改为打开", Access.BUTTON)
            batch.wait_for("资源上限", Access.BUTTON)
            batch.wait_for("开始解压", Access.BUTTON)
            until(lambda: len(batch.rows()) == 1 and str(nested) in batch.rows()[0],
                  "Deep review does not contain exactly the nested archive")
            batch.shot("02-deep-only")
            w.wait_for("开始压缩", Access.BUTTON)
            w.wait_for("共 1 项")
            w.wait_for("文件  " + note.name, Access.ENTRY)
            w.shot("03-pack-only")
        except Exception:
            w.record["batch_last_controls"] = [i.name for i in batch.ax.snapshot()][:42]
            batch.shot("failure-deep")
            raise
        batch.close()
        w.wait_for("开始压缩", Access.BUTTON)
        w.key(wc.VK_ESCAPE)
        w.wait_for("首页.txt", Access.ENTRY)
        tabs(w, [book])
        w.shot("04-open-only")
    history(folder.parent, [book])
    require(inventory(folder) == before, "Reviewing intake changed the source directory")
    result.update(submissions=1, pack_draft=note.name, deep_draft=nested.name,
                  opened=book.name, drafts_cancelled=True, inputs_unchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({"limits": limits, "recent": recent, "mixed": mixed}))
