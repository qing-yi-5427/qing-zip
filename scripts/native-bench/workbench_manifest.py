"""Verify ordinary SHA-256 manifests in isolated GPUI windows.

Keep UIA observation intervals. They include dispatch and observation overhead
and do not measure display scanout or the underlying hashing throughput.
"""
import time

import win32con as wc

from host import digest
from workbench import Access, launch, main, require, same_tree, until
from workbench_output import edit
from workbench_tools import field, has


TOOL = "核对 SHA-256 清单"
SHOW = "显示全部"
FILTER = "仅看问题"
SUMMARY = "清单结果  "
SUCCESS = "清单列出的文件均已通过核对。"


def begin(w, source, directory):
    w.button("工具箱", Access.BUTTON)
    w.button(TOOL, Access.BUTTON)
    field(w, "清单文件", source)
    if directory != source.parent:
        edit(w, "核对目录", str(directory), str(source.parent))
    w.button("开始", Access.BUTTON)


def mixed(exe, root, out, result):
    folder = root/"data"
    nested = folder/"文件夹"
    nested.mkdir(parents=True)
    data = {"ok.txt": b"original", "文件夹/other.txt": b"changed"}
    for name, payload in data.items():
        (folder / name).write_bytes(payload)
    outside = root/"ok.txt"
    outside.write_bytes(b"different")
    checksum = digest(folder/"ok.txt")
    source = root/"manifest.sha256"
    # An ordinary directory exists but cannot be read as a regular file.
    # The relative escape is rejected during parsing, before any file open.
    lines = ["# Original positions include comments and blank lines", "",
             f"{checksum} *ok.txt", f"SHA256 (文件夹/other.txt) = {checksum}",
             f"{checksum} *missing.txt", f"{checksum} *文件夹",
             f"{digest(outside)} *../ok.txt", "malformed"]
    raw = "\r\n".join(lines).encode("utf-8-sig")
    source.write_bytes(raw)
    with launch(exe, [], root/"profile", out, result) as w:
        begin(w, source, folder)
        w.wait_for(SUMMARY + "一致 1  ·  不一致 1  ·  缺失 1  ·  无法读取 1  ·  清单行无效 2")
        until(lambda: has(w, "状态  部分完成"), "Inconsistent manifest marked complete")
        w.absent(SUCCESS)
        w.wait_for("第 4 行    不一致    文件夹/other.txt", Access.ENTRY)
        w.wait_for("第 5 行    缺失    missing.txt", Access.ENTRY)
        w.wait_for("第 6 行    无法读取    文件夹", Access.ENTRY)
        w.wait_for("第 7 行    清单行无效    ../ok.txt", Access.ENTRY)
        w.absent("第 3 行    一致    ok.txt")
        w.shot("01-issues")
        w.button(SHOW, Access.BUTTON)
        w.wait_for("第 3 行    一致    ok.txt", Access.ENTRY)
        w.shot("02-all")
        w.button(FILTER, Access.BUTTON)
        w.absent("第 3 行    一致    ok.txt")
        w.wait_for("第 6 行    无法读取    文件夹", Access.ENTRY)
        w.shot("03-problems")
    same_tree(folder, data)
    require(outside.read_bytes() == b"different" and source.read_bytes() == raw,
            "Changed the manifest or external control")
    result.update(external_root=True, unreadable_directory=True, escape_rejected=True,
                  matched=1, different=1, missing=1, unreadable=1, invalid=2)


def switch(w, current, following, row):
    point = w.ax.point(current, Access.BUTTON)
    w.record["actions"].append([current, *point])
    sent = w.input.click(*point)
    lower = 0
    while time.perf_counter() - sent < 5:
        before = time.perf_counter()
        items = w.ax.snapshot()
        end = time.perf_counter()
        if any(i.role == Access.BUTTON and i.name == following for i in items) and any(
                i.role == Access.ENTRY and i.name == row for i in items):
            return dict(command=current, lower_ms=round(lower, 3),
                        upper_ms=round((end - sent)*1000, 3))
        lower = (before - sent)*1000
        time.sleep(.003)
    raise TimeoutError("Manifest filter did not update the visible list")


def large(exe, root, out, result):
    path = root/"ok.txt"
    path.write_bytes(b"abc")
    sha = digest(path)
    source = root/"large.sha256"
    line = f"{sha} *ok.txt\n"
    with source.open("x", encoding="utf-8", newline="\n") as f:
        f.write("# positions\n" + line)
        for i in range(99998):
            f.write(f"{sha} *../not-in-scope-{i:05}.txt\n")
        f.write(line)
    initial = digest(source)
    first = "第 2 行    一致    ok.txt"
    last = "第 100001 行    一致    ok.txt"
    issue = "第 3 行    清单行无效    ../not-in-scope-00000.txt"
    last_issue = "第 100000 行    清单行无效    ../not-in-scope-99997.txt"
    with launch(exe, [], root/"profile", out, result) as w:
        begin(w, source, root)
        until(lambda: any(i.name.startswith((SUMMARY, "状态  失败", "请填写路径"))
                          for i in w.ax.snapshot()), "No large report", 90)
        w.wait_for(SUMMARY + "一致 2  ·  清单行无效 99998")
        w.absent(SUCCESS)
        w.wait_for(issue, Access.ENTRY)
        w.absent(first)
        size = sum(i.role == Access.ENTRY for i in w.ax.snapshot())
        require(0 < size < 32, "UIA exposed offscreen rows as visible")
        w.shot("01-issues")
        w.key(wc.VK_END)
        w.wait_for(last_issue, Access.ENTRY)
        w.shot("02-last-issue")
        samples = []
        for _ in range(6):
            samples.append(switch(w, SHOW, FILTER, first))
            w.key(wc.VK_END)
            w.wait_for(last, Access.ENTRY)
            samples.append(switch(w, FILTER, SHOW, issue))
            w.absent(first)
            w.key(wc.VK_END)
            w.wait_for(last_issue, Access.ENTRY)
        w.button(SHOW, Access.BUTTON)
        w.key(wc.VK_END)
        w.wait_for(last, Access.ENTRY)
        w.shot("03-all-end")
        w.key(wc.VK_HOME)
        w.wait_for(first, Access.ENTRY)
        w.shot("04-all-home")
    require(digest(source) == initial and digest(path) == sha, "Source changed")
    result.update(transitions=samples, first_view=size, entries=100000,
                  matched=2, invalid=99998, same_inputs=True, digest=initial)


if __name__ == "__main__":
    raise SystemExit(main({"mixed": mixed, "large": large}))
