"""Verify the location command on a private desktop without starting Explorer."""
from hashlib import sha256
from pathlib import Path
import time

import win32con as wc

from host import environment
from workbench import Access, TEXT, archive, launch, main, require, same_tree, until


FILE = "已核对文件位置（隔离模式）"
FOLDER = "已核对文件夹位置（隔离模式）"
MISSING = "原位置不存在或文件已移走，请刷新后重试。"


def confirm(w, text):
    status = w.wait_for(text, Access.STATUS)
    require(not status.focus, "Location feedback stole focus")
    w.record["actions"].append(["confirmation", text, status.role])


def location(exe, root, out, result):
    binary = exe.read_bytes()
    for marker in ("QING_ZIP_ISOLATED", FILE, FOLDER, MISSING):
        require(marker.encode() in binary, "Expected the isolated location handler")
    result["isolated_binary"] = sha256(binary).hexdigest()
    del binary
    profile = root/"profile"
    env = environment(profile, False, {})
    require(env["QING_ZIP_ISOLATED"] == "1" and Path(env["LOCALAPPDATA"]) == profile/"local"
            and all(Path(env[key]) == profile/"temp" for key in ("TMP", "TEMP", "TMPDIR")),
            "Missing isolated profile")

    inputs = root/"普通文件"
    inputs.mkdir()
    source = inputs/"资料, v2.zip"
    files = {"首页.txt": TEXT, "末页.txt": b"complete"}
    original = archive(files)
    with source.open("xb") as stream:
        stream.write(original)
    before = source.stat()
    folder = inputs/source.stem
    moved = inputs/"新位置"
    with launch(exe, [source], profile, out, result) as w:
        scale = w.input.scale
        w.input.resize(round(1080*scale), round(1020*scale))
        time.sleep(.2)
        w.wait_for("首页.txt", Access.ENTRY)
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("打开所在位置", Access.MENU)
        confirm(w, FILE)
        w.shot("01-file")
        w.button("解压到", Access.BUTTON)
        require(w.wait_for("保存到", Access.EDIT).focus, "Destination did not receive focus")
        w.submit()
        until(lambda: same_tree(folder, files), "Ordinary output folder is incomplete")
        w.button("任务", Access.BUTTON)
        w.button("详情", Access.BUTTON)
        w.wait_for("结果  " + str(folder))
        w.button("打开结果位置", Access.BUTTON)
        confirm(w, FOLDER)
        w.shot("02-folder")
        w.key(wc.VK_ESCAPE)
        w.absent(FOLDER)
        w.button("详情", Access.BUTTON)
        w.wait_for("结果  " + str(folder))
        # Move only the verified output of this invocation, leaving the job
        # sheet open on its original path to exercise a stale result.
        require(folder.parent == inputs and not moved.exists(), "Unexpected fixture location")
        folder.rename(moved)
        w.button("打开结果位置", Access.BUTTON)
        w.wait_for(MISSING)
        w.absent(FOLDER)
        w.shot("03-moved")
        w.key(wc.VK_ESCAPE)
    after = source.stat()
    require(before.st_ino == after.st_ino and before.st_mtime_ns == after.st_mtime_ns
            and source.read_bytes() == original, "The input archive changed")
    same_tree(moved, files)
    require(set(inputs.iterdir()) == {source, moved}, "Unexpected output was created")
    result.update(file_resolved=True, folder_resolved=True, missing_refused=True, ordinary_enter=True,
                  source_sha256=sha256(original).hexdigest(), original_retained=True)


if __name__ == "__main__":
    raise SystemExit(main({"location": location}))
