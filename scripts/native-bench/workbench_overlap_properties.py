"""B05/B09. Nested overlapping selection, byte totals, timestamp and empty file.

An isolated workbench on a private desktop. Ordinary generated ZIP inputs
only. Do not invoke external applications, archives on disk outside the
fixture, clipboard commands or any mutation in the application.
"""
from datetime import datetime
import zipfile

import win32con as wc

from browser import hashes, only, view
from workbench import Access, hosted_scratch, ROOT, launch, main, require, until
from workbench_header import CHECK, expect as header
from workbench_list_focus import inspect_selection

DATE = (2025, 6, 11, 13, 24, 22)
PARENT, SUB = "Project/", "Project/Notes/"
CHILD = SUB + "cost.txt"
EMPTY = SUB + "blank.txt"
TEXT = {PARENT: b"", SUB: b"", CHILD: b"hello world", EMPTY: b"",
        PARENT + "readme.md": b"abc", "Project-old/bypass.txt": b"excluded"}
NAMES = [*TEXT, "Project-old/"]


def selected(w, members):
    expected = {name: name in members for name in NAMES}
    until(lambda: inspect_selection(w, expected) == expected,
          f"Wrong selection, expected {members}")


def properties(w, files, directories, size):
    w.button("选中项的更多操作", Access.BUTTON)
    w.button("属性", Access.MENU)
    w.wait_for("所选项目属性")
    w.wait_for(f"文件  {files} 个文件，{directories} 个显式文件夹")
    w.wait_for(f"已知大小  {size} 字节")
    w.wait_for("加密项  0")
    require(not any("文件大小未知" in i.name for i in w.ax.snapshot()),
            "A zero-length member was treated as unknown")


def close(w):
    w.key(wc.VK_ESCAPE)
    only(w, *NAMES)


def timestamp(w):
    prefix = "修改时间  "
    labels = [i.name[len(prefix):] for i in w.ax.snapshot() if i.name.startswith(prefix)]
    require(len(labels) == 1, "Expected one modification timestamp")
    fields = labels[0].split("\n原始    ")
    local = datetime(*DATE)
    require(fields[0] == local.strftime("%Y-%m-%d %H:%M:%S"),
            f"Wrong local DOS timestamp {fields[0]!r}")
    # A local DOS date may arrive unchanged. If the engine supplies a
    # separate UTC value, compare it to the fixture in the local time zone.
    if len(fields) > 1:
        require(len(fields) == 2 and fields[1].endswith("Z"), "Unexpected raw timestamp")
        utc = datetime.fromisoformat(fields[1][:-1] + "+00:00")
        require(utc.astimezone().replace(tzinfo=None) == local,
                "The raw and displayed timestamps disagree")
    return labels[0]


def overlap(exe, root, out, result):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve() == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Expected a fresh private worktree TEMP")
    source, profile = root / "Overlap.zip", root / "profile"
    with zipfile.ZipFile(source, "x", zipfile.ZIP_STORED) as archive:
        for name, body in TEXT.items():
            archive.writestr(zipfile.ZipInfo(name, DATE), body)
    before = hashes([source])
    with launch(exe, [source], profile, out, result) as w:
        only(w, PARENT, "Project-old/")
        view(w, "平铺子目录")
        only(w, *NAMES)
        header(w, 0, result)
        w.button(PARENT, Access.ENTRY)
        selected(w, {PARENT})
        w.button("选择 " + SUB, CHECK)
        selected(w, {PARENT, SUB})
        w.button("选择 " + CHILD, CHECK)
        selected(w, {PARENT, SUB, CHILD})
        header(w, 2, result)
        w.shot("01-selected")
        properties(w, 3, 2, 14)  # descendants exactly once, no Project-old
        w.shot("02-all-project")
        close(w)
        selected(w, {PARENT, SUB, CHILD})
        w.button("选择 " + PARENT, CHECK)
        selected(w, {SUB, CHILD})
        properties(w, 2, 1, 11)
        w.shot("03-notes")
        close(w)
        w.button("选择 " + SUB, CHECK)
        selected(w, {CHILD})
        properties(w, 1, 0, 11)
        w.wait_for("包内路径  " + CHILD)
        w.wait_for("加密  否")
        w.wait_for("大小  11 B    11 字节")
        result["modified"] = timestamp(w)
        w.shot("04-child")
        close(w)
        w.button(EMPTY, Access.ENTRY)
        selected(w, {EMPTY})
        properties(w, 1, 0, 0)
        w.wait_for("包内路径  " + EMPTY)
        w.wait_for("大小  0 B    0 字节")
        w.shot("05-empty")
        close(w)
    require(hashes([source]) == before and set(root.iterdir()) == {source, profile},
            "Selection or property inspection wrote an output or altered the ZIP")
    result.update(original=before, totals=[14, 11, 11, 0], no_overlap=True, zero_known=True)


if __name__ == "__main__":
    raise SystemExit(main({"overlap": overlap}))
