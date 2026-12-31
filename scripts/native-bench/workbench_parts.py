"""T04. Split and join ordinary generated files in isolated native windows."""
from functools import partial
import hashlib
import json
import shutil

import win32con as wc

from host import digest
from workbench import Access, launch, main, require, same_tree, until
from workbench_tools import field, has, join, sha


MANIFEST = "qing-zip-parts.json"
MIB = 1024 * 1024
UNITS = {
    "bytes": ("字节", 37, 37, 85),
    "kib": ("KiB", 2, 2048, 4096),
    "mib": ("MiB", 1, MIB, MIB*2 + 1),
    "gib": ("GiB", 1, MIB*1024, 1024*MIB + 1),
}


def begin(w, source, unit, size):
    w.button("分割文件")
    field(w, "来源文件", source)
    field(w, "每块大小", size, 3)
    if unit != "MiB":
        w.button("单位 MiB")
        w.button(unit, Access.MENU)
    w.wait_for("单位 " + unit)
    return w.ax.point("开始", Access.BUTTON)


def receipt(w, expected, operation):
    def completed():
        return any(i.name.startswith((expected, "状态  失败", "状态  已取消", "请填写路径"))
                   for i in w.ax.snapshot())

    try:
        until(completed, "No " + operation + " receipt", 60)
        require(has(w, expected), operation + " did not complete")
    except (RuntimeError, TimeoutError):
        w.shot("unexpected-" + operation)
        raise


def units(exe, root, out, result, *, kind):
    unit, amount, limit, length = UNITS[kind]
    source = root/"data.bin"
    require(shutil.disk_usage(root).free > 4*length + 512*MIB, "Insufficient scratch space")
    folder = root/(source.name + ".parts")
    # Independently compute the part boundaries and digests while writing.
    # Keep even the 1 GiB + 1 case within a few MiB of resident test data.
    block = bytes(range(251)) * (MIB//251)
    whole = hashlib.sha256()
    rows = []
    with source.open("xb") as stream:
        for i, start in enumerate(range(0, length, limit)):
            size = min(length-start, limit)
            part = hashlib.sha256()
            for offset in range(0, size, len(block)):
                data = block[:min(len(block), size-offset)]
                stream.write(data)
                part.update(data)
                whole.update(data)
            rows.append(dict(size=size, sha256=part.hexdigest(), name=f"data.bin.{i+1:03}"))
    checksum = whole.hexdigest()

    def verify(joined):
        names = {r["name"] for r in rows} | {MANIFEST}
        if joined:
            names.add(source.name)
            require(digest(folder/source.name) == checksum, "Combined data differs")
        require({p.name for p in folder.iterdir()} == names, "Unexpected output paths")
        require((folder/MANIFEST).read_bytes() == manifest, "Split manifest changed during join")
        for row in rows:
            path = folder/row["name"]
            require(path.stat().st_size == row["size"] and digest(path) == row["sha256"],
                    "Incorrect part contents: " + row["name"])

    with launch(exe, [], root/"profile", out, result) as w:
        w.button("工具箱")
        begin(w, source, unit, amount)
        w.shot("01-settings")
        w.button("开始")
        receipt(w, "分块数  ", "split")
        w.wait_for(f"分块数  {len(rows)}")
        w.wait_for(f"原始字节  {length}")
        w.wait_for(f"SHA-256  {checksum}")
        w.shot("02-split")
        w.key(wc.VK_ESCAPE)
        manifest = (folder/MANIFEST).read_bytes()
        values = json.loads(manifest)
        require(values["version"] == 1 and values["name"] == source.name
                and values["parts"] == rows and values["sha256"] == checksum
                and values["size"] == length, "Incorrect split manifest")
        verify(False)
        join(w, folder/"data.bin.001", length)
        receipt(w, "合并字节  ", "join")
        w.wait_for("已按清单校验各分块和合并文件。")
        w.wait_for(f"合并字节  {length}")
        w.wait_for(f"SHA-256  {checksum}")
        w.shot("03-join")
    verify(True)
    require(digest(source) == checksum, "Split changed source")
    result.update(unit=unit, amount=amount, part_sizes=[r["size"] for r in rows],
                  length=length, sha256=checksum, original_preserved=True)


def cancel(exe, root, out, result, *, splitting):
    folder = root/"work"
    folder.mkdir()
    source = folder/("payload.bin" if splitting else "payload.bin.001")
    # The job sheet is intentionally delayed for fast operations. Use an
    # ordinary input long enough to issue cancellation after real output starts.
    length = 16 if splitting else 768
    require(shutil.disk_usage(root).free > (2*length + 512)*MIB, "Insufficient scratch space")
    block = bytes(range(256))*(MIB//256)
    with source.open("xb") as stream:
        for _ in range(length):
            stream.write(block)
    before = digest(source)
    published = folder/("payload.bin.parts" if splitting else "payload.bin")
    with launch(exe, [], root/"profile", out, result) as w:
        w.button("工具箱")
        if splitting:
            point = begin(w, source, "KiB", 4)
        else:
            w.button("合并文件")
            field(w, "首卷 .001", source)
            point = w.ax.point("开始", Access.BUTTON)
        w.shot("01-target")
        w.input.click(*point)
        cancel_button = w.ax.point("取消任务", Access.BUTTON)
        # Only cancel once the worker holds a live scratch directory or file.
        # This distinguishes a cancelled write from an abandoned settings sheet.
        until(lambda: any(p != source for p in folder.iterdir()),
              "No in-progress output found")
        require(not published.exists(), "Published before the cancellation check")
        w.input.click(*cancel_button)
        w.record["actions"].extend([["开始", *point], ["取消任务", *cancel_button]])
        until(lambda: has(w, "状态  已取消"), "Cancellation not acknowledged", 30)
        w.absent("取消任务")
        w.shot("02-cancelled")
        require(not published.exists() and list(folder.iterdir()) == [source],
                "Partial or private output still present")
    require(list(folder.iterdir()) == [source] and digest(source) == before,
            "Cancelled operation changed source or left data")
    result.update(observed_stage=True, no_partial_publish=True, cancelled=True,
                  original_preserved=True, source_mib=length, sha256=before)


def empty(exe, root, out, result):
    source = root/"zero.txt"
    source.write_bytes(b"")
    folder = root/(source.name + ".parts")
    with launch(exe, [], root/"profile", out, result) as w:
        w.button("工具箱")
        begin(w, source, "字节", 1)
        w.button("开始")
        w.wait_for("分块数  1")
        w.wait_for("原始字节  0")
        w.wait_for("SHA-256  " + sha(b""))
        w.shot("01-empty-split")
        w.key(wc.VK_ESCAPE)
        manifest = (folder/MANIFEST).read_bytes()
        expected = {"zero.txt.001": b"", MANIFEST: manifest}
        same_tree(folder, expected)
        join(w, folder/"zero.txt.001", 0)
        w.wait_for("已按清单校验各分块和合并文件。")
        w.wait_for("合并字节  0")
        w.wait_for("SHA-256  " + sha(b""))
        w.shot("02-empty-join")
    same_tree(folder, {**expected, source.name: b""})
    require(source.read_bytes() == b"", "Empty source was lost")
    result.update(empty_roundtrip=True, original_preserved=True)


CASES = {name: partial(units, kind=name) for name in UNITS}
CASES.update(empty=empty, cancel_split=partial(cancel, splitting=True),
             cancel_join=partial(cancel, splitting=False))


if __name__ == "__main__":
    raise SystemExit(main(CASES))
