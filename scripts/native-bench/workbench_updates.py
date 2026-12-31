"""Reopen each ordinary ZIP and verify the update policy against fixed source times."""
from datetime import datetime
import os
import zipfile

import win32con as wc

from creation_controls import read_prefs
from host import digest
from workbench import Access, TEXT, launch, main, require, same_archive, until
from workbench_add import begin, source

STAMP = (2022, 7, 11, 12, 0, 0)
BASE_NS = int(datetime(*STAMP).timestamp()) * 1_000_000_000
ACCESS_NS = 1_609_603_200_000_000_000
DAY = 86_400_000_000_000
MODES = {
    "fresh": "仅更新已有文件",
    "update": "更新较新或同时间不同大小的文件，并添加新文件",
    "add": "添加并替换同名文件",
}


def policy(exe, root, out, result, mode):
    sample = root/"archive.zip"
    profile = root/"profile"
    before = {"docs/newer.txt": b"old", "docs/older.txt": b"keep older input",
              "docs/equal.txt": b"111", "docs/length.txt": b"1", "keep.txt": TEXT,
              "docs/no-source.txt": b"must remain"}
    with zipfile.ZipFile(sample, "x") as z:
        for name, data in before.items():
            z.writestr(zipfile.ZipInfo(name, STAMP), data, zipfile.ZIP_DEFLATED)
    files = {"newer.txt": (b"newer", DAY), "older.txt": (b"older", -DAY),
             "equal.txt": (b"222", 0), "length.txt": (b"longer", 0), "absent.txt": (TEXT, 0)}
    folder = root/"docs"
    folder.mkdir()
    for name, (data, delta) in files.items():
        path = folder/name
        path.write_bytes(data)
        os.utime(path, ns=(ACCESS_NS, BASE_NS + delta))
    expected = before.copy()
    for name, (data, _) in files.items():
        if mode != "add" and name in ("equal.txt", "older.txt"):
            continue
        if mode == "fresh" and name == "absent.txt":
            continue
        expected["docs/" + name] = data
    with launch(exe, [sample], profile, out, result) as w:
        begin(w)
        source(w, folder)
        if mode != "add":
            w.button("更新方式 " + MODES["add"])
            w.button(MODES[mode], Access.MENU)
        w.button("尽量保留来源文件的访问时间")
        w.shot("01-mode")
        w.button("添加并替换" if mode == "add" else "更新", Access.BUTTON)
        # Repeatedly opening the ZIP while ReplaceFileW is pending can
        # itself prevent the commit. Read only after the UI acknowledges it.
        w.wait_for("压缩包已按所选方式更新。")
        same_archive(sample, expected)
        names = [n.name for n in w.ax.snapshot()]
        require(any(n.startswith("状态  部分完成") for n in names) and
                any("访问时间" in n and "尽力保护" in n for n in names),
                "The input-time limitation must stay visible alongside the commit")
        w.shot("02-committed")
        w.button("关闭", Access.BUTTON)
        w.wait_for("keep.txt", Access.ENTRY)
    for name, (data, delta) in files.items():
        path = folder / name
        stat = path.stat()
        require(stat.st_atime_ns == ACCESS_NS and stat.st_mtime_ns == BASE_NS + delta,
                f"Source timestamps changed for {name}")
        require(path.read_bytes() == data, f"Source contents changed for {name}")
    require(read_prefs(profile).get("addPreserve") is True, "Add preference was lost")
    with launch(exe, [sample], profile, out, result) as w:
        w.button("docs/", Access.ENTRY)
        w.key(wc.VK_RETURN)
        w.wait_for("docs/length.txt", Access.ENTRY)
        if mode == "fresh":
            w.absent("docs/absent.txt")
        else:
            w.wait_for("docs/absent.txt", Access.ENTRY)
        w.shot("03-reopened")
    result.update(mode=mode, verified=sorted(expected), timestamps_preserved=True,
                  add_preference=True, archive_sha256=digest(sample))


def add(exe, root, out, result):
    policy(exe, root, out, result, "add")


def update(exe, root, out, result):
    policy(exe, root, out, result, "update")


def fresh(exe, root, out, result):
    policy(exe, root, out, result, "fresh")


def scoped(exe, root, out, result):
    sample = root/"inside.zip"
    profile = root/"profile"
    old = {"draft.txt": b"at root", "A/draft.txt": b"in A", "B/draft.txt": b"in B"}
    with zipfile.ZipFile(sample, "x") as z:
        for key, value in old.items():
            z.writestr(key, value)
    path = root/"draft.txt"
    path.write_bytes(b"edited under B only")
    expected = old | {"B/draft.txt": path.read_bytes()}
    before = digest(sample)
    original_id = sample.stat().st_ino
    with launch(exe, [sample], profile, out, result) as w:
        w.button("B/", Access.ENTRY)
        w.key(wc.VK_RETURN)
        w.wait_for("B/draft.txt", Access.ENTRY)
        w.button("添加", Access.BUTTON)
        w.wait_for("包内位置  /B/")
        source(w, path)
        w.wait_for("添加并替换", Access.BUTTON)
        w.shot("01-target")
        w.key(wc.VK_ESCAPE)
        w.absent("添加并替换")
        require(digest(sample) == before, "Cancelled operation changed archive")
        w.button("添加", Access.BUTTON)
        source(w, path)
        w.button("添加并替换", Access.BUTTON)
        # Both the old and new listings contain this name. Observe atomic
        # publication through file identity, without opening the old ZIP.
        until(lambda: sample.stat().st_ino != original_id,
              "The replacement ZIP did not appear")
        result["zip_replaced"] = True
        w.wait_for("添加", Access.BUTTON)
        w.wait_for("B/draft.txt", Access.ENTRY)
        same_archive(sample, expected)
        w.shot("02-updated")
    require(path.read_bytes() == expected["B/draft.txt"], "Source changed")
    result.update(cancel_preserved=True, target="B/", neighbours_preserved=True,
                  sha256=digest(sample))


if __name__ == "__main__":
    raise SystemExit(main({fn.__name__: fn for fn in (add, update, fresh, scoped)}))
