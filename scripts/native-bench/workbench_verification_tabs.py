"""E04. Closing unrelated tabs while a selected ZIP extraction is publishing.

An ordinary reviewed ZIP of >=16 MiB is needed for the direct worker to
retain proof of a completed selected extraction. Window actions, real files
and task status are the assertions. A brief read-sharing check on this
fixture alone is supporting evidence, not proof of a particular decoder.
"""
import hashlib
from pathlib import Path
import re
import zipfile

import pywintypes
import win32con as wc
import win32file
from creation_controls import seed
from workbench import Access, hosted_scratch, Window, launch, main, require, until

ROOT = Path(__file__).resolve().parents[2]
FIRST = b"explicit first selection\n"
PREFIX = "智能解压  ·  source.zip  ·  "
CLOSE = "关闭标签  ·  "


def identity(path):
    info = path.stat()
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    return [info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, digest]


def has_reader(root, archive, before):
    # Only the exact regular ZIP just created here. No write, creation,
    # replacement, deletion, metadata update or long-lived handle.
    require(archive == root / "source.zip" and archive.resolve(strict=True) == archive
            and identity(archive) == before, "Unexpected read-sharing target")
    try:
        handle = win32file.CreateFile(str(archive), wc.GENERIC_READ,
                                      wc.FILE_SHARE_WRITE | wc.FILE_SHARE_DELETE, None,
                                      wc.OPEN_EXISTING, wc.FILE_ATTRIBUTE_NORMAL, None)
    except pywintypes.error as failure:
        if failure.winerror == 32:  # ERROR_SHARING_VIOLATION only
            return True
        raise
    handle.Close()
    return False


def payload(index):
    return f"selected member {index:05}\n".encode() * 8


def fixture(root):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve() == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Use an independent isolated worktree evidence TEMP")
    archive, side = root / "source.zip", root / "side.zip"
    # Enough publication time even if the private desktop refreshes slowly.
    count = 13400 if Window.functional_delay >= .1 else 8700
    with zipfile.ZipFile(archive, "x", zipfile.ZIP_DEFLATED) as z:
        z.writestr("first.txt", FIRST)
        z.writestr("leave.txt", b"not selected here\n" * 932068)  # >16 MiB uncompressed
        for i in range(count):
            z.writestr(f"files/item-{i:05}.txt", payload(i))
    with zipfile.ZipFile(side, "x") as z:
        z.writestr("side.txt", b"unrelated tab\n")
    return archive, side, count


def select_and_submit(w, member, shot):
    w.button(member, Access.ENTRY)
    w.button("解压选中", Access.BUTTON)
    w.wait_for("解压范围 已选 1 项")
    w.wait_for("同名文件 停止并提示")
    w.shot(shot)
    w.button("解压", Access.BUTTON)
    w.absent("保存到")


def running(w):
    return next((i.name for i in w.ax.snapshot() if i.role == Access.BUTTON
                 and i.name.startswith(PREFIX)
                 and re.fullmatch(r"(?:进行中|[0-9]{1,3}%)", i.name[len(PREFIX):])), None)


def done(w):
    def finished():
        items = w.ax.snapshot()
        require(not any(i.name.startswith("状态  已取消") or
                        i.name == PREFIX + "已取消" for i in items),
                "A selected extraction was cancelled without a user request")
        return any(i.name == PREFIX + "已完成" and i.role == Access.BUTTON for i in items)
    until(finished, "Expected a completed selection", 120)


def unrelated(exe, root, out, result):
    a, b, count = fixture(root)
    profile, output = root / "profile", root / "source"
    first, folder = output / "first.txt", output / "files"
    before = {p.name: identity(p) for p in (a, b)}
    result.update(source=before, requested=count)
    require(not has_reader(root, a, before[a.name]), "Source already held at baseline")
    seed(profile, sameFolder=True, overwrite="error", deepExtract=False,
         openAfter=False, closeAfter=False, reduceMotion=True, status=True, theme="light")
    with launch(exe, [a, b], profile, out, result) as w:
        w.wait_for(b.name, Access.TAB)
        w.button(a.name, Access.TAB)
        w.wait_for("first.txt", Access.ENTRY)
        w.wait_for("files/", Access.ENTRY)
        select_and_submit(w, "first.txt", "01-single")
        done(w)
        require(list(output.iterdir()) == [first] and first.read_bytes() == FIRST,
                "Selection expanded before the second request")
        result["held_after_first"] = has_reader(root, a, before[a.name])
        require(result["held_after_first"], "No retained read handle. Check worker and build")
        w.shot("02-first-complete")
        select_and_submit(w, "files/", "03-folder")
        w.functional_delay = 0

        def publishing():
            if not folder.is_dir() or not running(w):
                return False
            seen = sum(1 for _ in folder.iterdir())
            if not 0 < seen < count:
                return False
            result["visible_before_close"] = seen
            return True

        until(publishing, "No publication window for a close attempt", 80)
        # A is active. Its close must be refused. B then disappears from
        # the same rendered tab strip, ruling out a stale pre-click frame.
        close_a = CLOSE + a.name + "  Ctrl+W"
        w.button(close_a, Access.BUTTON)
        w.button(CLOSE + b.name, Access.BUTTON)
        until(lambda: [i.name for i in w.ax.snapshot() if i.role == Access.TAB] == [a.name],
              "Expected only the active job's source tab")
        w.wait_for(close_a, Access.BUTTON)
        result["status_after_close"] = running(w)
        require(result["status_after_close"], "No active selection after closing side tab")
        result["visible_after_close"] = sum(1 for _ in folder.iterdir())
        require(0 < result["visible_after_close"] < count,
                "Close was outside the publication window")
        result.update(busy_tab_retained=True, unrelated_closed=True)
        w.shot("04-busy-retained", 0)
        done(w)
        require(set(output.iterdir()) == {first, folder} and first.read_bytes() == FIRST,
                "Previous output changed or selection expanded")
        require(len(list(folder.iterdir())) == count, "Incorrect publication count")
        for i in range(count):
            require((folder / f"item-{i:05}.txt").read_bytes() == payload(i),
                    f"Incorrect member {i}")
        result["verified"] = count + 1
        result["held_after_second"] = has_reader(root, a, before[a.name])
        require(result["held_after_second"], "No retained read handle on remaining source")
        w.shot("05-second-complete")
        w.button(close_a, Access.BUTTON)
        w.absent(close_a)
        until(lambda: not any(i.role == Access.TAB and i.name == a.name
                              for i in w.ax.snapshot()), "Finished tab did not close")
        until(lambda: not has_reader(root, a, before[a.name]), "Source read handle retained")
        result["released_after_close"] = True
        w.shot("06-closed")
    require(not (root / "side").exists() and not (output / "leave.txt").exists(),
            "Another tab or an unselected file was extracted")
    result["after"] = {p.name: identity(p) for p in (a, b)}
    require(before == result["after"], "A synthetic source changed")


if __name__ == "__main__":
    raise SystemExit(main({"unrelated": unrelated}))
