"""Toolbox Enter -> real local job -> result, with and without a page switch.

Only use owned windows on a private desktop, a new profile and synthetic
ordinary files. No clipboard, external editor, network or shell actions.
"""
from hashlib import sha256
import time

import win32con as wc

from workbench import Access, ROOT, archive, launch, main, require, until
from workbench_digests import add
from workbench_focus_windows import expect_focus
from workbench_tool_return import SEARCH, private
from workbench_tools import field, has


def fixture(root, name, payload):
    require(root.name.startswith("qing-native-") and str(root).isascii()
            and root.resolve(strict=True) == root and not any(root.iterdir())
            and root.is_relative_to((ROOT/"evidence").resolve()),
            "Expected an empty private workbench fixture")
    sample = root/name
    with sample.open("xb") as stream:
        stream.write(payload)
    return sample, root/"profile"


def begin(w, query, label):
    w.button("工具箱", Access.BUTTON)
    w.button(SEARCH, Access.EDIT)
    expect_focus(w, SEARCH)
    w.input.text(query)
    w.wait_for("找到 1 个工具", Access.STATUS)
    w.wait_for(label, Access.BUTTON)
    w.absent("分割文件")
    expect_focus(w, SEARCH)
    w.shot("01-filtered")
    w.submit()


def checksum(exe, root, out, result):
    payload = b"Only the checksum input for this private window.\r\n" * 219
    path, profile = fixture(root, "report.txt", payload)
    expected = sha256(payload).hexdigest()
    with launch(exe, [], profile, out, result) as w:
        private(w, exe, profile)
        begin(w, "SHA-256 HASH", "文件校验值")
        w.wait_for("比对值", Access.EDIT)
        add(w, path)
        w.wait_for("文件  " + path.name, Access.ENTRY)
        w.shot("02-input")
        w.button("计算", Access.BUTTON)
        w.wait_for(f"SHA256    {path}", Access.ENTRY)
        w.wait_for(expected)
        w.shot("03-result")
        w.key(wc.VK_ESCAPE)
        w.wait_for("找到 1 个工具", Access.STATUS)
        w.wait_for("文件校验值", Access.BUTTON)
        w.absent("分割文件")
        expect_focus(w, SEARCH)
        w.shot("04-returned")
        # A selected-all replacement would also yield zero matches. Backspace
        # must therefore restore exactly the same single result, without a click.
        w.input.text("q")
        w.wait_for("未找到工具", Access.STATUS)
        expect_focus(w, SEARCH)
        w.key(wc.VK_BACK)
        w.wait_for("找到 1 个工具", Access.STATUS)
        w.wait_for("文件校验值", Access.BUTTON)
        w.absent("核对 SHA-256 清单")
        expect_focus(w, SEARCH)
        w.shot("05-restored")
    require(path.read_bytes() == payload and set(root.iterdir()) == {path, profile},
            "Calculating checksums changed the input or created an extra output")
    result.update(sha256=expected, submitted=True, search_restored=True, typing_verified=True)


def switch(exe, root, out, result):
    selected = "selected.txt"
    marker = "This archive row owns the keyboard after the task."
    data = archive({"other.txt": b"not the target", selected: marker.encode()})
    source, profile = fixture(root, "active.zip", data)
    with launch(exe, [source], profile, out, result) as w:
        private(w, exe, profile)
        w.wait_for(selected, Access.ENTRY)
        begin(w, "LZMA", "性能测试")
        # Keep this task active across the switch without a large disk fixture.
        field(w, "线程数", 1, 3)
        field(w, "轮数", 2, 2)
        w.button("字典大小 16 MiB")
        w.wait_for("256 KiB", Access.MENU)
        w.key(wc.VK_HOME)
        w.submit()
        w.wait_for("字典大小 256 KiB")
        w.button("开始测试", Access.BUTTON)
        w.wait_for("转到后台", Access.BUTTON)
        until(lambda: len(w.app.pids()) > 1, "No benchmark worker", 5)
        w.shot("02-running")
        w.button("转到后台", Access.BUTTON)
        w.button(source.name, Access.TAB)
        w.button(selected, Access.ENTRY)
        expect_focus(w, selected)
        require(len(w.app.pids()) > 1, "Tool finished before the archive had focus")
        result["worker_during_switch"] = True
        w.shot("03-active-archive")
        until(lambda: len(w.app.pids()) == 1, "Tool worker did not exit", 90)
        time.sleep(.55)
        w.wait_for(selected, Access.ENTRY)
        w.absent("引擎报告")
        expect_focus(w, selected)
        w.shot("04-settled")
        # Verify the actual keyboard owner after the delayed completion.
        w.key(wc.VK_SPACE)
        w.wait_for(marker)
        w.shot("05-preview")
        w.key(wc.VK_ESCAPE)
        w.button("任务", Access.BUTTON)
        until(lambda: has(w, "引擎基准测试  ·  已完成"), "Missing tool completion", 15)
        w.shot("06-history")
        w.button("工具箱", Access.BUTTON)
        w.wait_for("找到 1 个工具", Access.STATUS)
        w.wait_for("性能测试", Access.BUTTON)
        w.absent("分割文件")
    require(source.read_bytes() == data and set(root.iterdir()) == {source, profile},
            "Changing pages altered the original ZIP or created another output")
    result.update(sha256=sha256(data).hexdigest(), completed=True,
                  archive_focus_retained=True, query_retained=True)


if __name__ == "__main__":
    raise SystemExit(main({"checksum": checksum, "switch": switch}))
