"""Creation options on private GPUI windows, with independent archive checks."""
from __future__ import annotations

from functools import partial
import os
import random

import win32con as wc

from creation_controls import begin, choose, choices, click, complete, current, number, read_prefs
from creation_reader import (contents, exact_output, hashed, seven_metadata,
                             verify_timestamp, zip_evidence)
from host import digest
from workbench import Access, TEXT, launch, main, require, until
from workbench_presets import CASES as PRESET_CASES


PAYLOAD = TEXT * 120
ALL_FORMATS = ("ZIP 7Z ZIPX TAR TGZ TBZ2 TXZ TZST GZIP BZIP2 XZ ZSTD BROTLI LZ4 LZ5 "
               "LIZARD WIM SFX ISO LZH").split()
ZIP = ["自动", "Deflate", "Deflate64", "ZSTD", "Store", "BZip2", "LZMA", "PPMd"]
SEVEN = ["自动", "LZMA2", "LZMA", "ZSTD", "Brotli", "LZ4", "LZ5", "Lizard", "Kanzi",
         "PPMd", "BZip2", "Copy"]
FORMATS = {
    "ZIP": ZIP,
    "7Z": SEVEN,
    "SFX": ["自动", "LZMA2", "LZMA", "PPMd", "BZip2", "Copy"],
    "ZIPX": ["自动", "XZ", "Store"],
}
LEVELS = {"BROTLI": [0, 1, 5, 9, 11], "LZ4": [1, 5, 9, 12], "LZ5": [1, 5, 9, 15],
          "LIZARD": [10, 19, 29, 49], "LZH": [0, 5]}


def menus(exe, root, out, result):
    """Inspect the live menus and both directions of the level/method coupling."""
    with launch(exe, [], root/"profile", out, result) as w:
        begin(w)
        formats = choices(w, "格式")
        require(formats == ALL_FORMATS, f"Unexpected format inventory: {formats}")
        result.update(formats=formats, methods={}, levels={})
        for format_name, expected in FORMATS.items():
            choose(w, "格式", format_name)
            methods = choices(w, "方法")
            require(methods == expected, f"{format_name} method inventory: {methods}")
            result["methods"][format_name] = methods
            stored = "Copy" if format_name in {"7Z", "SFX"} else "Store"
            choose(w, "方法", stored)
            require(current(w, "压缩级别") == "0", f"{stored} did not set level zero")
            choose(w, "压缩级别", 5)
            require(current(w, "方法") == "自动", "Normal level retained storage-only method")
            choose(w, "压缩级别", 0)
            require(current(w, "方法") == stored, f"Level zero did not select {stored}")
            w.shot(f"01-{format_name.lower()}")
            choose(w, "方法", methods[1])
            require(current(w, "压缩级别") == "5", "Compressed method retained level zero")
        for format_name, expected in LEVELS.items():
            choose(w, "格式", format_name)
            levels = list(map(int, choices(w, "压缩级别")))
            require(levels == expected, f"{format_name} levels: {levels}")
            result["levels"][format_name] = levels
        choose(w, "格式", "TAR")
        names = [item.name for item in w.ax.snapshot()]
        hidden = ("修改时间 ", "访问时间 ", "创建时间 ", "压缩包时间 ", "压缩级别 ", "方法 ")
        require(not any(name.startswith(hidden) or name == "保留来源访问时间" for name in names),
                "Unsupported controls still exposed on TAR")
        w.shot("02-tar")
        w.key(wc.VK_ESCAPE)


def archive_method(exe, root, out, result, *, fmt, method):
    source = root / "记录.txt"
    source.write_bytes(PAYLOAD)
    with launch(exe, ["--compress-files", source], root/"profile", out, result) as w:
        begin(w, shell=True)
        if fmt != "ZIP":
            choose(w, "格式", fmt)
        choose(w, "方法", method)
        expected_level = "0" if method in ("Store", "Copy") else "5"
        require(current(w, "压缩级别") == expected_level, "Unexpected method level")
        w.shot("01-options")
        complete(w)
        w.shot("02-created")
    target = exact_output(root, "." + fmt.lower())
    if fmt == "7Z":
        before = digest(target)
        _, items = seven_metadata(exe, root, target)
        require(len(items) == 1 and items[0]["Path"] == source.name, "Unexpected 7z input")
        actual = items[0].get("Method", "")
        require(actual.split(":")[0] == method, f"{method} requested, found {actual}")
        require(contents(exe, root, target) == PAYLOAD == source.read_bytes() and digest(target) == before,
                "7z source, archive or decoded bytes differ")
        result.update(method=actual, archive_sha256=before, source_sha256=hashed(PAYLOAD),
                      decoder="7-Zip", bytes=len(PAYLOAD))
    else:
        result.update(zip_evidence(exe, root, target, method, source, PAYLOAD))
    result.update(requested=method, format=fmt, level=int(expected_level))


def invalid(exe, root, out, result):
    source = root / "limits.txt"
    source.write_bytes(TEXT)
    result["rejections"] = []
    with launch(exe, ["--compress-files", source], root/"profile", out, result, accept_exit=True) as w:
        begin(w, shell=True)
        choose(w, "方法", "Deflate64")
        for i, (label, tested, low, high) in enumerate([
                ("分卷大小", "8589934592", 1, 8589934591),
                ("线程数", "0", 1, 256),
                ("线程数", "257", 1, 256),
                ("字长或阶数", "258", 3, 257)], 1):
            number(w, label, tested)
            w.button("开始压缩", Access.BUTTON)
            w.wait_for(f"请为{label}输入 {low} 到 {high} 之间的整数。")
            require(w.wait_for(label, Access.EDIT).focus, "Create did not focus invalid option")
            click(w, "保存为预设…", Access.BUTTON)
            w.absent("预设名称")
            w.wait_for(f"请为{label}输入 {low} 到 {high} 之间的整数。")
            require(w.wait_for(label, Access.EDIT).focus, "Save did not focus invalid option")
            require(not read_prefs(root/"profile").get("profiles"), "Invalid preset saved")
            w.shot(f"0{i}-invalid")
            require({p.name for p in root.iterdir()} == {source.name, "profile"},
                    "Invalid options reached publication")
            result["rejections"].append([label, tested])
            number(w, label, "", previous=tested)
        w.key(wc.VK_ESCAPE)
    require(source.read_bytes() == TEXT, "Invalid option attempt changed input")


def method_change(exe, root, out, result):
    from workbench_presets import save
    profile = root/"profile"
    with launch(exe, [], profile, out, result) as w:
        begin(w)
        choose(w, "方法", "Deflate")
        number(w, "字长或阶数", 258)
        choose(w, "方法", "Deflate64")
        w.wait_for("字长或阶数超出新方法的范围，已改为自动。")
        w.shot("01-adjusted")
        save(w)

        def saved_word(value):
            presets = read_prefs(profile).get("profiles", [])
            return (len(presets) == 1 and presets[0]["parameters"]["method"] == "Deflate64"
                    and presets[0]["parameters"]["oa-word-size"] == value)

        until(lambda: saved_word(""), "Out-of-range word size persisted")
        choose(w, "方法", "Deflate")
        number(w, "字长或阶数", "257")
        choose(w, "方法", "Deflate64")
        save(w, replacement=True)
        until(lambda: saved_word("257"), "Legal word size was silently discarded")
        w.shot("02-retained")
        w.key(wc.VK_ESCAPE)
    require(set(root.iterdir()) == {profile}, "Unexpected files while editing the preset")
    result.update(invalid_reset=True, allowed_preserved=True)


def volumes(exe, root, out, result):
    folder = root / "samples"
    folder.mkdir()
    generator = random.Random(21831)
    inputs = {f"part-{i}.bin": generator.randbytes(1_130_000) for i in (1, 2)}
    for name, data in inputs.items():
        (folder / name).write_bytes(data)
    with launch(exe, ["--compress-folder", folder], root/"profile", out, result) as w:
        begin(w, shell=True)
        choose(w, "格式", "7Z")
        choose(w, "方法", "LZMA2")
        number(w, "分卷大小", 1)
        number(w, "线程数", 2)
        number(w, "字长或阶数", 32)
        choose(w, "字典大小", 1)
        choose(w, "固实压缩", "启用")
        choose(w, "固实块上限", 16)
        w.wait_for("分卷大小单位 MiB")
        w.shot("01-volumes")
        w.button("开始压缩", Access.BUTTON)
        w.wait_for("按计划创建", Access.BUTTON)
        w.wait_for("每卷上限  1 MiB")
        w.wait_for("samples.7z.001", Access.ENTRY)
        require(not any(p.is_file() for p in root.iterdir()), "Published before volume review")
        w.shot("02-plan")
        w.button("按计划创建", Access.BUTTON)
        w.wait_for("查看结果")
        w.shot("03-finished")
    result.update(check_volumes(exe, root, folder, inputs))


def check_volumes(exe, root, folder, inputs):
    parts = sorted(p for p in root.iterdir() if p.is_file())
    require(len(parts) == 3 and [p.suffix for p in parts] == [".001", ".002", ".003"]
            and len({p.stem for p in parts}) == 1, "Unexpected volume set")
    sizes = [p.stat().st_size for p in parts]
    require(sizes[:2] == [1 << 20] * 2 and 0 < sizes[2] < 1 << 20, "Unexpected volume sizes")
    hashes = list(map(digest, parts))
    header, members = seven_metadata(exe, root, parts[0])
    # In 7z listings directories may have just Attributes = D. Never drop
    # ordinary zero-length members or accept an unexpected empty directory.
    folders = [entry for entry in members if entry.get("Folder") == "+"
               or entry.get("Attributes", "").startswith("D")]
    require([d["Path"] for d in folders] in ([], [folder.name]), "Unexpected split directory")
    files = [entry for entry in members if entry not in folders]
    expected = {f"{folder.name}/{name}": data for name, data in inputs.items()}
    names = [f["Path"].replace("\\", "/") for f in files]
    require(sorted(names) == sorted(expected) and
            all(int(f["Size"]) == len(expected[name]) for name, f in zip(names, files)),
            "Different split archive members")
    require(header.get("Solid") == "+" and all(f["Method"] == "LZMA2:20" for f in files),
            "Expected a solid LZMA2 stream with a 1 MiB dictionary")
    decoded = contents(exe, root, parts[0])
    require(decoded == b"".join(expected[n] for n in names), "Decoded split bytes differ")
    require(list(map(digest, parts)) == hashes and
            all((folder / n).read_bytes() == b for n, b in inputs.items()),
            "A source or volume changed while validating")
    return dict(volume_bytes=sizes, volumes=hashes, method=files[0]["Method"], solid=True,
                decoded_sha256=hashed(decoded), decoder="7-Zip")


def timestamps(exe, root, out, result, *, shell=False):
    source, profile = root/"dates.txt", root/"profile"
    source.write_bytes(TEXT)
    os.utime(source, ns=(1_609_603_200_000_000_000, 1_641_081_600_000_000_000))
    original = source.stat()
    birth = getattr(original, "st_birthtime_ns", original.st_ctime_ns)
    args = ["--compress-files", source] if shell else []
    with launch(exe, args, profile, out, result) as w:
        begin(w, None if shell else source, shell=shell)
        choose(w, "格式", "7Z")
        choose(w, "修改时间", "不保存")
        choose(w, "创建时间", "保存")
        choose(w, "访问时间", "保存")
        choose(w, "压缩包时间", "取来源中的最新时间")
        click(w, "保留来源访问时间")
        w.shot("01-times")
        complete(w)
        w.shot("02-created")
    stat = source.stat()
    path = exact_output(root, ".7z")
    stamp = path.stat().st_mtime_ns
    result.update(source_access=[original.st_atime_ns, stat.st_atime_ns],
                  source_modification=[original.st_mtime_ns, stat.st_mtime_ns], archive_modified=stamp)
    require(stat.st_atime_ns == original.st_atime_ns, "Source access time changed")
    require(stat.st_mtime_ns == stamp == original.st_mtime_ns, "Latest modification time not applied")
    _, members = seven_metadata(exe, root, path)
    require(len(members) == 1 and members[0]["Path"] == source.name, "Unexpected date test entry")
    item = members[0]
    require(not item.get("Modified"), "Member modified time was stored")
    verify_timestamp(item["Created"], birth)
    verify_timestamp(item["Accessed"], original.st_atime_ns)
    require(contents(exe, root, path) == source.read_bytes() == TEXT, "Date options changed the bytes")
    result.update(created=item["Created"], accessed=item["Accessed"], bytes_verified=True)
    times = read_prefs(profile).get("compressionTimes", {})
    require(times == {"oa-store-mtime": "false", "oa-store-ctime": "true", "oa-store-atime": "true",
                      "oa-archive-time": "latest", "oa-preserve-atime": True},
            "Creation time choices did not survive process exit")
    with launch(exe, [], profile, out, result) as w:
        begin(w)
        for label, expected in (("修改时间", "不保存"), ("创建时间", "保存"), ("访问时间", "保存"),
                                ("压缩包时间", "取来源中的最新时间")):
            require(current(w, label) == expected, f"{label} was lost on restart")
        w.shot("03-restart")
        w.key(wc.VK_ESCAPE)
    result.update(persisted=times)


CASES = {case.__name__: case for case in (menus, invalid, volumes, timestamps)}
CASES["shell_times"] = partial(timestamps, shell=True)
for fmt, methods in (("ZIP", ZIP[1:]), ("ZIPX", ("Store", "XZ")), ("7Z", ("Copy", "LZMA2"))):
    for method in methods:
        CASES[f"{fmt}_{method}".lower()] = partial(archive_method, fmt=fmt, method=method)
CASES.update(PRESET_CASES)
CASES["method_change"] = method_change


if __name__ == "__main__":
    raise SystemExit(main(CASES))
