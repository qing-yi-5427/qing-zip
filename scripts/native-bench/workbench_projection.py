"""Verify destination edits against GPUI's actual preview and extracted files.

Only window-local messages are used. No clipboard, special paths or recycling.
UIA observation intervals include dispatch and probing. They are not frame times.
"""
from pathlib import Path
import time

import win32con as wc

from browser import hashes, zip_file
from browser_scale import fixture
from creation_controls import seed
from host import digest
from metrics import competing_compilers
from pair_probe import begin_job, elapsed, end_job, observe
from workbench import Access, TEXT, launch, main, require, same_tree, until
from workbench_output import edit

SMART = "智能创建同名目录"
DEEP = "深度解压内层压缩包"
LABEL = "预计位置  "
FIRST = "交付-00000.txt"
COUNT = 100_000
ARCHIVE_SHA256 = "36f1651de39cdce5090091b4e1578fcfd909e4fb4d22d7fffb9ceea123b29074"
# A trailing slash alone leaves the projected string unchanged.
EDITS = (r"\d", *"elivery-01", "-new")


def large_archive(root):
    return fixture(root, "交付.zip", (f"交付-{i:05}.txt" for i in range(COUNT)))


def wait_location(w, started, root, expected, command):
    # Record the exact path suffix but omit the machine's temporary root.
    prefix = LABEL + str(root) + "\\"
    require((LABEL + str(expected)).startswith(prefix), "Projection left its test root")
    wanted = str(expected)[len(str(root))+1:]

    def labels(items):
        return [i.name[len(prefix):] if i.name.startswith(prefix) else None
                for i in items if i.name.startswith(LABEL)]

    return observe(w, started, command, labels, lambda names: names == [wanted], 22)


def measure(w, sample, result):
    """Use the same input events and target names in each native build."""
    w.ax.find(FIRST, Access.ENTRY, timeout=48)
    w.wait_for("按名称排序", Access.BUTTON)
    until(lambda: w.app.pids() == [w.app.pid], "Listing process is still active")
    time.sleep(.22)
    result["compilersBefore"] = competing_compilers()
    x, y = w.ax.point("解压到", Access.BUTTON)
    result["point"] = [x, y]
    result["open"] = wait_location(w, w.input.click(x, y), sample.parent,
                                   sample.parent/sample.stem, "解压到")
    require(w.wait_for("保存到", Access.EDIT).focus, "Destination did not receive focus")
    w.key(wc.VK_END)
    time.sleep(.20)
    begin_job(w.app, result)
    destination = str(sample.parent)
    events = result["edits"] = []
    # One acknowledged edit per dispatch. The two bursts are not single keys.
    result["sequenceStartMs"] = elapsed(w.app)
    for index, chunk in enumerate(EDITS):
        destination += chunk
        event = wait_location(w, w.input.text(chunk), sample.parent,
                              Path(destination)/sample.stem, [index, chunk])
        events.append(dict(characters=len(chunk), **event))
    result["sequenceEndMs"] = elapsed(w.app)
    result["sequence_ms"] = result["sequenceEndMs"] - result["sequenceStartMs"]
    time.sleep(.30)
    end_job(w.app, result)
    result["compilersAfter"] = competing_compilers()
    require(not Path(destination).exists(), "A preview created the output")
    w.wait_for(LABEL + str(Path(destination)/sample.stem))
    w.shot("01-edited")
    w.button(SMART)
    w.wait_for(LABEL + destination)
    w.button(SMART)
    w.wait_for(LABEL + str(Path(destination)/sample.stem))
    w.shot("02-restored")
    w.key(wc.VK_ESCAPE)
    w.ax.find(FIRST, Access.ENTRY, timeout=48)
    require(not Path(destination).exists(), "Cancel published a file")


def large(exe, root, out, result):
    sample = large_archive(root)
    profile = root/"profile"
    seed(profile, theme="light", sameFolder=True, reduceMotion=True)
    original = digest(sample)
    with launch(exe, [sample], profile, out, result) as w:
        measure(w, sample, result)
    require(digest(sample) == original, "Archive changed during input")
    result.update(archive=original, rows=COUNT)


def pending(exe, root, out, result):
    sample = large_archive(root)
    saved = digest(sample)
    profile = root/"profile"
    seed(profile, theme="light", sameFolder=True, reduceMotion=True)
    with launch(exe, [sample], profile, out, result) as w:
        w.ax.find(FIRST, Access.ENTRY, timeout=48)
        w.input.click(*w.ax.point("解压到", Access.BUTTON))
        until(lambda: w.wait_for("保存到", Access.EDIT).focus, "Destination did not get focus")
        point = w.ax.point(SMART)
        was_pending = any(i.name == LABEL + "正在计算…" for i in w.ax.snapshot())
        w.input.key(wc.VK_END)
        w.input.text(r"\xy")
        w.input.click(*point)
        direct = LABEL + str(root/"xy")
        w.wait_for(direct)
        w.shot("01-direct")
        w.wait_for(direct)
        w.button(SMART)
        w.wait_for(LABEL + str(root/"xy"/sample.stem))
        w.shot("02-smart")
        w.button(SMART)
        w.wait_for(direct)
        w.key(wc.VK_ESCAPE)
        w.ax.find(FIRST, Access.ENTRY, timeout=48)
    require(digest(sample) == saved and not (root/"xy").exists(), "Preview modified files")
    result.update(archive=saved, rows=COUNT, loadingObserved=was_pending, scopeVerified=True)


def availability(w, *, submit, copy):
    checks = {"解压": submit, "查看同名文件": submit, "复制预计路径": copy}
    until(lambda: all(w.wait_for(label, Access.BUTTON).enabled == state
                      for label, state in checks.items()), "Incorrect destination actions")


def incomplete(exe, root, out, result):
    sample = zip_file(root, "简报.zip", {"01.txt": TEXT, "02.txt": TEXT})
    before = hashes([sample])
    with launch(exe, [sample], root/"profile", out, result) as w:
        w.wait_for("01.txt", Access.ENTRY)
        w.ax.request_enablement()
        w.button("解压到", Access.BUTTON)
        w.wait_for(LABEL + str(root/sample.stem))
        w.key(wc.VK_END)
        for _ in str(root):
            w.input.key(wc.VK_BACK)
        w.wait_for(LABEL + "请填写路径。")
        availability(w, submit=False, copy=False)
        w.shot("01-empty")
        w.input.text("relative")
        w.wait_for(LABEL + "请选择目标文件夹的完整路径。")
        availability(w, submit=False, copy=False)
        w.shot("02-relative")
        w.submit()
        w.button("解压", Access.BUTTON)
        w.button("查看同名文件", Access.BUTTON)
        w.wait_for(LABEL + "请选择目标文件夹的完整路径。")
        w.absent("同名文件核对")
        w.absent("请选择目标文件夹的完整路径。")
        w.button("原包目录", Access.BUTTON)
        w.wait_for(LABEL + str(root/sample.stem))
        availability(w, submit=True, copy=True)
        w.shot("03-restored")
        w.key(wc.VK_ESCAPE)
        w.wait_for("01.txt", Access.ENTRY)
    require(not (root/sample.stem).exists() and hashes([sample]) == before,
            "Invalid destination changed an input")
    result.update(unchanged=True)


def scopes(exe, root, out, result):
    items = {"第一份.txt": TEXT, "剩余.txt": b"second", "说明/资料.md": TEXT[:62]}
    sample = zip_file(root, "月报.zip", items)
    saved = hashes([sample])
    destination = root/"reports"
    with launch(exe, [sample], root/"profile", out, result) as w:
        w.button("第一份.txt", Access.ENTRY)
        w.button("解压选中", Access.BUTTON)
        w.wait_for(LABEL + str(root/sample.stem/"第一份.txt"))
        edit(w, "保存到", str(destination), str(root))
        w.wait_for(LABEL + str(destination/sample.stem/"第一份.txt"))
        w.button(SMART)
        w.wait_for(LABEL + str(destination/"第一份.txt"))
        w.shot("00-direct-file")
        w.button(SMART)
        w.wait_for(LABEL + str(destination/sample.stem/"第一份.txt"))
        w.button("解压范围 已选 1 项")
        w.button("整个压缩包", Access.MENU)
        w.button(SMART)
        w.wait_for(LABEL + str(destination))
        w.shot("01-direct")
        w.button(DEEP)
        w.wait_for(LABEL + str(destination/sample.stem) + "（遇重名编号）")
        w.shot("02-deep")
        w.button(DEEP)
        w.wait_for(LABEL + str(destination))
        w.button(SMART)
        w.button("解压范围 整个压缩包")
        w.button("已选 1 项", Access.MENU)
        w.wait_for(LABEL + str(destination/sample.stem/"第一份.txt"))
        w.shot("03-selected")
        w.button("解压", Access.BUTTON)
        until(lambda: (destination/sample.stem/"第一份.txt").read_bytes() == TEXT, "Selected output")
        w.wait_for("第一份.txt", Access.ENTRY)
    same_tree(destination, {sample.stem+"/第一份.txt": TEXT})
    require(hashes([sample]) == saved, "Original changed")
    result.update(selectionConfirmed=True, contentVerified=True)


def wrapped(exe, root, out, result):
    item = "Book/子目录/第一份.txt"
    items = {item: TEXT, "Book/子目录/其他.txt": b"sibling", "说明.txt": b"outside"}
    sample = zip_file(root, "book.zip", items)
    saved = hashes([sample])
    with launch(exe, [sample], root/"profile", out, result) as w:
        for name in ("Book/", "Book/子目录/"):
            w.button(name, Access.ENTRY)
            w.key(wc.VK_RETURN)
        w.wait_for(item, Access.ENTRY)
        w.button("解压目录", Access.BUTTON)
        w.wait_for(LABEL + str(root/"Book"/"子目录"))
        w.shot("01-folder")
        w.key(wc.VK_ESCAPE)
        w.button(item, Access.ENTRY)
        w.button("解压选中", Access.BUTTON)
        w.wait_for(LABEL + str(root/item))
        w.shot("02-member")
        w.button(SMART)
        w.wait_for(LABEL + str(root/item))
        w.button(SMART)
        w.wait_for(LABEL + str(root/item))
        w.button("解压", Access.BUTTON)
        until(lambda: (root/item).read_bytes() == TEXT, "Wrong wrapper or selected output")
        w.wait_for(item, Access.ENTRY)
    same_tree(root/"Book", {"子目录/第一份.txt": TEXT})
    require(hashes([sample]) == saved and not (root/"说明.txt").exists(), "Extraction scope changed")
    result.update(wrapperPreserved=True, contentVerified=True)


if __name__ == "__main__":
    raise SystemExit(main({test.__name__: test for test in (large, incomplete, scopes, pending, wrapped)}))
