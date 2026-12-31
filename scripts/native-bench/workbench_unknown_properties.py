"""Inspect a GZIP member whose expanded size is not established by listing.

Use standard Python GZIP and two fresh disposable profiles. Distinguish an
unknown unpacked length, a real packed length and the sum of known lengths.
"""
from functools import partial
import gzip

import win32con as wc

from browser import only
from host import digest
from workbench import Access, ROOT, launch, main, require
from workbench_row_info import metadata


def totals(w):
    w.wait_for("文件  1 个文件，0 个显式文件夹")
    w.wait_for("已知大小  0 字节")
    w.wait_for("另有 1 个文件大小未知。")
    w.wait_for("加密项  0")


def exercise(exe, root, out, result, empty):
    require(root.is_relative_to(ROOT / "evidence") and not any(root.iterdir()),
            "Use a new disposable test directory")
    name = "readme.txt"
    archive = root / (name + ".gz")
    profile = root / "profile"
    source = b"" if empty else b"Multiple ordinary lines\n" * 128
    with archive.open("xb") as stream:
        stream.write(gzip.compress(source, mtime=0))
    packed = archive.stat().st_size
    original = digest(archive)
    require(gzip.decompress(archive.read_bytes()) == source and 0 < packed < 1024,
            "Unexpected independent GZIP fixture")
    with launch(exe, [archive], profile, out, result) as w:
        only(w, name)
        rows = w.ax.read_fragment(lambda: metadata(w), record=w.record)
        expected = f"第 1 项，共 1 项，大小未知，压缩后 {packed} 字节"
        result["metadata"] = rows
        require(rows == {name: (1, expected)}, f"Unexpected accessible metadata: {rows}")
        w.button("属性", Access.BUTTON)
        w.wait_for("压缩包属性")
        totals(w)
        w.wait_for(f"当前文件大小  {packed} 字节")
        w.shot("01-archive")
        w.key(wc.VK_ESCAPE)
        only(w, name)
        w.button(name, Access.ENTRY)
        w.wait_for("已选 1 项，大小未知")
        w.shot("02-list")
        w.button("选中项的更多操作", Access.BUTTON)
        w.button("属性", Access.MENU)
        w.wait_for("所选项目属性")
        w.wait_for("包内路径  " + name)
        w.wait_for("大小  未知")
        w.wait_for(f"压缩后  {packed} B    {packed} 字节")
        w.wait_for("加密  否")
        totals(w)
        w.shot("03-member")
        w.key(wc.VK_ESCAPE)
        only(w, name)
        w.wait_for("已选 1 项，大小未知")
    require(digest(archive) == original and set(root.iterdir()) == {archive, profile}
            and gzip.decompress(archive.read_bytes()) == source, "GZIP or inputs changed")
    result.update(packed=packed, bytes=len(source), unknown=1, sha256=original, unchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({"empty": partial(exercise, empty=True),
                           "text": partial(exercise, empty=False)}))
