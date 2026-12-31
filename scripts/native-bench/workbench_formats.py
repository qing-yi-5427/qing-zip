"""Create all output formats via the actual Windows sheet, then decode without the app.

Use an explicit format in each external reader to reject a file with only the
requested suffix. SFX is read as data, never invoked. Extraction is to memory.
"""
from __future__ import annotations

import time
from functools import partial
from io import BytesIO
import tarfile
import zipfile

import win32con as wc

from creation_controls import begin, choose, complete, current
from creation_reader import hashed, reader, split_metadata
from host import digest
from workbench import Access, TEXT, launch, main, require, until


SUFFIXES = dict(zip=".zip", **{"7z": ".7z"}, zipx=".zipx", tar=".tar", tgz=".tar.gz",
                tbz2=".tar.bz2", txz=".tar.xz", tzst=".tar.zst", gzip=".gz",
                bzip2=".bz2", xz=".xz", zstd=".zst", brotli=".br", lz4=".lz4",
                lz5=".lz5", lizard=".liz", wim=".wim", sfx=".exe", iso=".iso", lzh=".lzh")
TAR_STREAMS = {"tgz": "gzip", "tbz2": "bzip2", "txz": "xz", "tzst": "zstd"}
SINGLE = ("gzip", "bzip2", "xz", "zstd", "brotli", "lz4", "lz5", "lizard")
EXTRA = {"7z": ("LZMA", "ZSTD", "Brotli", "LZ4", "LZ5", "Lizard", "Kanzi", "PPMd", "BZip2"),
         "sfx": ("LZMA2", "LZMA", "PPMd", "BZip2", "Copy")}
PAYLOAD = TEXT * 45 + bytes(range(256)) * 16


def decode(exe, root, target, name, fmt, result, method=None):
    file_type = TAR_STREAMS.get(fmt, {"sfx": "7z", "zipx": "zip"}.get(fmt, fmt))
    nana = file_type in {"zstd", "brotli", "lz4", "lz5", "lizard"} or method in {
        "Brotli", "LZ4", "LZ5", "Lizard", "Kanzi", "ZSTD"}
    result.update(decoder="NanaZip" if nana else "7-Zip", reader_type=file_type)
    if fmt == "sfx":
        stub = exe.parent / "runtime/7zip/7z.sfx"
        require(target.read_bytes().startswith(stub.read_bytes() + b"7z\xbc\xaf\x27\x1c"),
                "Unexpected SFX prefix or payload")
        result["stub_sha256"] = digest(stub)
    if fmt in {"zip", "zipx"}:
        with zipfile.ZipFile(target) as archive:
            require(archive.namelist() == [name], "Unexpected ZIP members")
            result["zip_method"] = archive.getinfo(name).compress_type
            require(result["zip_method"] == (95 if fmt == "zipx" else 8), "Unexpected ZIP method")
    options = [f"-t{file_type}", "-bsp0", "-bse2"]
    if fmt in {"7z", "sfx", "iso", "wim", "lzh"}:
        listing = reader(exe, root, target, ["l", "-slt", "-sccUTF-8", *options], nana=nana)
        header, rows = split_metadata(listing.decode("utf-8-sig"))
        members = [row for row in rows if row.get("Folder") != "+"]
        result["members"] = [row["Path"] for row in members]
        require(result["members"] == [name], f"Unexpected members: {result['members']}")
        actual = members[0].get("Method", header.get("Method", ""))
        result["method"] = actual
        if method:
            require(actual.split(":")[0].lower() == method.lower(),
                    f"Expected {method}, stored {actual}")
    data = reader(exe, root, target, ["x", "-so", "-y", *options], nana=nana)
    if fmt in TAR_STREAMS or fmt == "tar":
        raw = data if fmt in TAR_STREAMS else target.read_bytes()
        with tarfile.open(mode="r:", fileobj=BytesIO(raw)) as tar:
            require(tar.getnames() == [name] and tar.getmember(name).isfile(), "Unexpected TAR members")
            payload = tar.extractfile(name).read()
            if fmt == "tar":
                require(payload == data, "tarfile and 7-Zip disagree")
            data = payload
        result["tarfile"] = True
    return data


def created(exe, root, out, result, *, fmt, method=None):
    # An ASCII path also tests non-UTF encodings without relying on the host codepage.
    source = root / "sample.txt"
    source.write_bytes(PAYLOAD)
    result.update(format=fmt, requested=method or "auto")
    with launch(exe, ["--compress-files", source], root/"profile", out, result) as w:
        begin(w, shell=True)
        if fmt != "zip":
            choose(w, "格式", fmt.upper())
        if method:
            choose(w, "方法", method)
        require(current(w, "格式") == fmt.upper(), "Format changed")
        w.shot("01-settings")
        # Record slow ISO starts separately from integrity. Windows IMAPI
        # startup can outlast the ten-second ordinary archive threshold.
        start = time.monotonic()
        complete(w, timeout=45 if fmt == "iso" else 10)
        result["creation_ms"] = round((time.monotonic() - start) * 1000, 2)
        result["over_ten_seconds"] = result["creation_ms"] > 10000
        w.shot("02-output")
    target = root / (source.name + SUFFIXES[fmt])
    require({p.name for p in root.iterdir()} == {source.name, target.name, "profile"},
            f"Unexpected files after creation: {[p.name for p in root.iterdir()]}")
    before = digest(target)
    result.update(output=target.name, archive_sha256=before, archive_size=target.stat().st_size)
    decoded = decode(exe, root, target, source.name, fmt, result, method)
    require(decoded == PAYLOAD == source.read_bytes() and digest(target) == before,
            "Source, output or decoded content changed")
    result.update(source_sha256=hashed(PAYLOAD), decoded_sha256=hashed(decoded), bytes=len(decoded))


def multiple(exe, root, out, result, *, directory=False):
    sources = [root/"a.txt", root/"b.txt"]
    for path in sources:
        path.write_bytes(path.name.encode() + PAYLOAD)
    if directory:
        sources = [root/"folder"]
        sources[0].mkdir()
        (sources[0]/"input.txt").write_bytes(PAYLOAD)
    before = {p.relative_to(root): digest(p) for p in root.rglob("*") if p.is_file()}
    result["rejected"] = []
    with launch(exe, ["--compress-files", *sources], root/"profile", out, result,
                accept_exit=True) as w:
        begin(w, shell=True)
        for i, fmt in enumerate(SINGLE, 1):
            choose(w, "格式", fmt.upper())
            w.button("开始压缩", Access.BUTTON)
            w.wait_for("此格式每次只能压缩一个文件。可以分别压缩多个文件，或改用 ZIP。")
            w.shot(f"{i:02}-{fmt}")
            require({p.relative_to(root): digest(p) for p in root.rglob("*")
                     if p.is_file() and p.relative_to(root).parts[0] != "profile"} == before,
                    "Single stream rejection changed files")
            result["rejected"].append(fmt)
        w.key(wc.VK_ESCAPE)


def iso_cancel(exe, root, out, result):
    source = root / "sample.txt"
    source.write_bytes(PAYLOAD)
    original = digest(source)
    with launch(exe, ["--compress-files", source], root/"profile", out, result) as w:
        begin(w, shell=True)
        choose(w, "格式", "ISO")
        require(current(w, "格式") == "ISO", "Wrong output format")
        w.button("开始压缩", Access.BUTTON)
        until(lambda: any(i.name.startswith("正在生成 ISO 镜像") for i in w.ax.snapshot()),
              "Missing active ISO phase", timeout=15)
        result["observed_image_phase"] = True
        w.input.click(*w.ax.point("取消", Access.BUTTON))
        until(lambda: any("已取消" in i.name for i in w.ax.snapshot()),
              "No cancellation receipt", timeout=15)
        w.shot("01-cancelled")
        require(not any("一小时" in i.name for i in w.ax.snapshot()), "Cancel reported a timeout")
    require({p.name for p in root.iterdir()} == {source.name, "profile"}
            and digest(source) == original, "Cancel left output or changed input")
    result.update(source_sha256=original, source_unchanged=True, cancelled=True)


CASES = {fmt: partial(created, fmt=fmt) for fmt in SUFFIXES}
CASES["iso_cancel"] = iso_cancel
for fmt, methods in EXTRA.items():
    for method in methods:
        CASES[f"{fmt}_{method.lower()}"] = partial(created, fmt=fmt, method=method)
CASES.update(multiple=multiple, folder=partial(multiple, directory=True))


if __name__ == "__main__":
    raise SystemExit(main(CASES))
