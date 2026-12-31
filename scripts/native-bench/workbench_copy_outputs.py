"""C09. Paste a selected creation receipt on the process-private native desktop.

Requires a manually audited --exe and QING_TEST_PRIVATE_TEXT_SHA256.
No OS clipboard APIs, system input, external readers or published paste jobs.
"""
from __future__ import annotations

import argparse
from functools import partial
import os
from pathlib import Path
import random
import re
import sys
import tempfile
import zlib

import win32con as wc

from creation_controls import add_path, choose, click, current, number, seed
from host import digest
from workbench import Access, ROOT, TEXT, launch, main, require, same_archive, until
from workbench_deep_session import reach
from workbench_many_results import RESULT, VERIFIED, detail, put, stamps, tall
from workbench_preview_selection import verify_private


COPY = "复制文件"
SUCCESS = "已复制文件"
REJECT = "无法确认这些文件仍是刚创建的版本。未复制，请检查保存位置。"
PASTE = "粘贴文件"
MIB = 1 << 20
GATE = "QING_TEST_PRIVATE_TEXT_SHA256"


def pinned(exe):
    expected = os.environ.get(GATE, "").lower()
    require(re.fullmatch("[0-9a-f]{64}", expected) is not None,
            "An independently reviewed private-file SHA256 pin is required")
    require(exe.name == "qing-zip.exe" and digest(exe) == expected, "Unexpected test binary")
    return expected


def preflight():
    parser = argparse.ArgumentParser(add_help=False, allow_abbrev=False)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args, _ = parser.parse_known_args()
    exe = args.exe.resolve(strict=True)
    pinned(exe)
    binary = exe.read_bytes()
    for marker in ("QING_ZIP_ISOLATED", "隔离模式无法访问系统剪贴板。", PASTE, SUCCESS, REJECT):
        require(marker.encode("utf8") in binary, "Private-file version marker absent: " + marker)
    evidence = (ROOT / "evidence").resolve(strict=True)
    dest = args.out.resolve()
    require(dest.is_relative_to(evidence) and not dest.exists(), "Use a fresh evidence directory")
    for key in ("TEMP", "TMP", "TMPDIR"):
        path = os.environ.get(key)
        require(path and Path(path).resolve(strict=True).is_relative_to(evidence),
                f"{key} must name a private evidence scratch directory")
    require(Path(tempfile.gettempdir()).resolve(strict=True).is_relative_to(evidence),
            "Temporary files would leave the evidence tree")


def guard(w, exe, profile):
    # host.App.check uses EnumDesktopWindows against the owned desktop handle.
    # Verify the marker and pinned image again before each private copy or paste.
    verify_private(w, exe, profile)
    require(w.record["pid"] == w.app.pid and
            re.fullmatch(r"QzBench[0-9a-f]{32}", w.record["desktop"]) is not None,
            "Wrong private desktop or process")
    w.app.check(w.hwnd)


def create(w, files, *, split):
    w.button("新建压缩包", Access.BUTTON)
    w.wait_for("开始压缩", Access.BUTTON)
    for file in files:
        add_path(w, file)
    if len(files) > 1:
        click(w, "每个来源单独压缩")
    if split:
        w.button("高级选项")
        w.wait_for("分卷大小", Access.EDIT)
        if current(w, "格式") != "7Z":
            choose(w, "格式", "7Z")
        number(w, "分卷大小", 1)
    else:
        require(current(w, "格式") == "ZIP", "Not the default ZIP format")
    w.button("开始压缩", Access.BUTTON)
    w.wait_for("按计划创建", Access.BUTTON)
    if split:
        w.wait_for("每卷上限  1 MiB")
    for file in files:
        w.wait_for(file.name + (".7z.001" if split else ".zip"), Access.ENTRY)
    require(set(files[0].parent.iterdir()) == set(files), "Published before confirmation")
    w.shot("01-plan")
    w.button("按计划创建", Access.BUTTON)
    label = "分别压缩  ·  2 个压缩包" if len(files) > 1 else "创建压缩包  ·  " + files[0].name + ".7z"
    w.ax.find(label + "  ·  已完成", Access.BUTTON, timeout=45)


def show_receipt(w, groups, index):
    w.button("任务", Access.BUTTON)
    w.button("详情", Access.BUTTON)
    outputs = groups[index]
    if len(groups) > 1:
        w.wait_for(RESULT, Access.BUTTON)
        w.wait_for("已创建 2 / 2 个压缩包  ·  检查通过 2 个")
        # Move away first. Selecting the default row alone would miss stale cursors.
        for i in (1 - index, index):
            paths = groups[i]
            w.key(wc.VK_HOME if i == 0 else wc.VK_END)
            amount = f"  ·  {len(paths)} 卷" if len(paths) > 1 else ""
            entry = VERIFIED + "   " + paths[0].name + amount
            require(detail(w, entry, paths[0]) == entry + "\n" + str(paths[0]),
                    "Selected group differs from its planned path")
    else:
        w.wait_for("结果  " + str(outputs[0]))
        w.wait_for("新建压缩包已通过完整性检查。")
        for i, part in enumerate(outputs, 1):
            w.key(wc.VK_HOME if i == 1 else wc.VK_DOWN)
            label = f"第 {i} 卷"
            require(detail(w, label, part) == label + "\n" + str(part), "Wrong volume detail")
        # Leave the keyboard cursor on the final part. Copy must still start at .001.


def copy_receipt(w, exe, profile, stem, outputs, *, reject=False):
    label = COPY if len(outputs) == 1 else f"复制全部 {len(outputs)} 卷"
    guard(w, exe, profile)
    w.wait_for(label, Access.BUTTON)
    w.absent(SUCCESS)
    w.absent(REJECT)
    # Verified sizes and volume rows can push the action under the
    # scrolling details footer. Never click at an inferred coordinate.
    reach(w, label, Access.BUTTON)
    w.wait_for(REJECT if reject else SUCCESS)
    w.absent(SUCCESS if reject else REJECT)
    w.shot(stem)
    if any(i.name == label and i.role == Access.BUTTON for i in w.ax.snapshot()):
        w.key(wc.VK_ESCAPE)
    w.wait_for("主页", Access.BUTTON)


def pasted_sources(w, exe, profile, expected, stem):
    # Same A::Create as Ctrl+N, without touching global keyboard state.
    w.button("主页", Access.BUTTON)
    w.button("新建压缩包", Access.BUTTON)
    w.wait_for("共 0 项")
    w.wait_for(PASTE, Access.BUTTON)
    guard(w, exe, profile)
    w.button(PASTE, Access.BUTTON)
    w.wait_for(f"共 {len(expected)} 项")
    wanted = ["文件  " + p.name for p in expected]

    def rows():
        items = [n for n in w.ax.snapshot() if n.role == Access.ENTRY]
        if (len({n.rect[1] for n in items}) != len(items)
                or any(n.rect[0] >= n.rect[2] or n.rect[1] >= n.rect[3] for n in items)):
            return []
        return [n.name for n in sorted(items, key=lambda n: n.rect[1])]

    until(lambda: rows() == wanted, "Pasted source names, count or visible order differ")
    w.shot(stem + "-list")
    checked = []
    for i, path in enumerate(expected, 1):
        # The source list abbreviates folder names. The read-only 来源 pair
        # inside the alias editor exposes the exact path without copying text.
        w.button("编辑包内名称  ·  " + path.name, Access.BUTTON)
        w.wait_for("包内名称", Access.EDIT)
        node = w.wait_for("来源  " + str(path))
        checked.append(node.name.removeprefix("来源  "))
        w.shot(f"{stem}-path-{i}")
        w.key(wc.VK_ESCAPE)
        w.wait_for(PASTE, Access.BUTTON)
    until(lambda: rows() == wanted, "Viewing paths changed the pasted selection")
    w.key(wc.VK_ESCAPE)
    w.wait_for("主页", Access.BUTTON)
    return checked


def check_split(parts):
    raw = b"".join(p.read_bytes() for p in parts)
    sizes = [p.stat().st_size for p in parts]
    require(sizes[:-1] == [MIB] * (len(parts) - 1) and 0 < sizes[-1] <= MIB, "Wrong boundaries")
    require(raw.startswith(b"7z\xbc\xaf\x27\x1c") and len(raw) >= 32, "Missing 7z signature")
    # Validate the header chain over exactly the recorded parts. The app's
    # completed verification receipt is checked independently in show_receipt.
    start = 32 + int.from_bytes(raw[12:20], "little")
    end = start + int.from_bytes(raw[20:28], "little")
    require(zlib.crc32(raw[12:32]) == int.from_bytes(raw[8:12], "little")
            and 32 <= start < end == len(raw)
            and zlib.crc32(raw[start:end]) == int.from_bytes(raw[28:32], "little"),
            "7z header chain or part order differs")
    return sizes


def change_owned_middle(root, middle, case, original):
    # This is one normal file created in this case by the exact pinned app.
    # Move it to an unused name, or rewrite its own bytes in place. No deletion.
    require(middle.resolve(strict=True) == middle and middle.parent == root / "inputs"
            and middle.name == "02-data.bin.7z.002" and middle.is_file()
            and stamps([middle])[middle.name] == original, "Unexpected middle part")
    if case == "missing":
        holding = root / "withheld"
        holding.mkdir()
        kept = holding / middle.name
        require(not kept.exists(), "Refusing to replace any file")
        middle.rename(kept)
        require(not middle.exists() and stamps([kept])[kept.name] == original, "Part move failed")
        return kept
    require(case == "rewritten", "Unexpected negative case")
    changed = bytearray(middle.read_bytes())
    require(len(changed) == MIB, "Expected a full middle volume")
    changed[len(changed) // 2] ^= 1
    with middle.open("r+b") as stream:
        require(stream.write(changed) == len(changed), "Short fixture write")
    require(middle.read_bytes() == changed and digest(middle) != original[2]
            and middle.stat().st_ino == original[0], "Expected a same-size, in-place content change")
    return middle


def exercise(case, exe, root, out, result):
    pin = pinned(exe)
    require(root.name.startswith("qing-native-") and str(root).isascii()
            and root.resolve(strict=True) == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Use a new private worktree TEMP directory")
    split = case in ("split", "missing", "rewritten")
    negative = case in ("missing", "rewritten")
    folder, profile = root / "inputs", root / "profile"
    folder.mkdir()
    seed(profile, openAfter=False, closeAfter=False, reduceMotion=True)
    files, groups = [], []
    if case != "split":
        first = folder / "01-first.txt"
        put(first, b"first\n" + TEXT)
        files.append(first)
        groups.append([folder / (first.name + (".7z.001" if split else ".zip"))])
    last = folder / ("02-data.bin" if split else "02-last.txt")
    put(last, random.Random(57122).randbytes(2 * MIB + 113_017) if split else b"last\n" + TEXT)
    files.append(last)
    groups.append([folder / f"{last.name}.7z.{i:03d}" for i in (1, 2, 3)] if split
                  else [folder / (last.name + ".zip")])
    outputs = [p for group in groups for p in group]
    sources = stamps(files)
    original_paths = files + outputs
    result.update(pin=pin, requested=case, sources=sources, expected=[[p.name for p in g] for g in groups])
    with launch(exe, [], profile, out, result) as w:
        guard(w, exe, profile)
        tall(w, 1080)
        create(w, files, split=split)
        require(set(folder.iterdir()) == set(original_paths) and stamps(files) == sources,
                "Unexpected publication or changed input")
        result["published"] = published = stamps(outputs)
        if split:
            result["volume_bytes"] = [check_split(group) for group in groups]
        else:
            for src, group in zip(files, groups, strict=True):
                same_archive(group[0], {src.name: src.read_bytes()})

        selected = 0 if case == "first" else len(groups) - 1
        if negative:
            # Seed and read back a different, valid selection in this same
            # process. A refusal that clears the old offer must also fail.
            show_receipt(w, groups, 0)
            copy_receipt(w, exe, profile, "02-seed", groups[0])
            result["prior_selection"] = pasted_sources(w, exe, profile, groups[0], "03-before")
        show_receipt(w, groups, selected)
        w.shot("04-selected")
        require(stamps(outputs) == published and stamps(files) == sources,
                "Preparing the selection changed a published output or input")
        protected = list(original_paths)
        if case == "split":
            extra = folder / (last.name + ".7z.004")
            put(extra, b"ordinary adjacent file, not a recorded output")
            protected.append(extra)
            result["unrelated_neighbour"] = extra.name
        if negative:
            middle = groups[selected][1]
            owned = change_owned_middle(root, middle, case, published[middle.name])
            protected[protected.index(middle)] = owned
            result.update(changed_part=middle.name, changed_identity=stamps([owned])[owned.name])
        frozen = stamps(protected)
        copy_receipt(w, exe, profile, "05-refused" if negative else "05-copied",
                     groups[selected], reject=negative)
        expected = groups[0] if negative else groups[selected]
        result["pasted_paths"] = pasted_sources(w, exe, profile, expected, "06-after")
        if negative:
            require(result["pasted_paths"] == result["prior_selection"], "Old selection was lost")
        result.update(verified_order=True, selected_index=selected, refused=negative)
    require(set(folder.iterdir()) == {p for p in protected if p.parent == folder}
            and stamps(protected) == frozen and stamps(files) == sources,
            "Copy, paste, path inspection or shutdown changed a private file")
    roots = {folder, profile}
    if case == "missing":
        roots.add(root / "withheld")
        require(list((root / "withheld").iterdir()) == [owned], "Held volume changed")
    require(set(root.iterdir()) == roots, "Unexpected extra output")
    result.update(inputs_preserved=True, files_unchanged_after_probe=True)


def unchecked(exe, root, out, result):
    from workbench_created import PASSED, set_check

    pin = pinned(exe)
    require(root.name.startswith("qing-native-") and str(root).isascii()
            and root.resolve(strict=True) == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Use a fresh private evidence directory")
    folder, profile = root / "inputs", root / "profile"
    folder.mkdir()
    seed(profile, openAfter=False, closeAfter=False, reduceMotion=True)
    files = [folder / "01-first.txt", folder / "02-last.txt"]
    outputs = [p.with_name(p.name + ".zip") for p in files]
    for src in files:
        put(src, src.name.encode("ascii") + b"\n" + TEXT)
    sources = stamps(files)
    result.update(pin=pin, requested="unchecked", sources=sources, selected_index=0)

    def original_rows(w):
        w.wait_for("已创建 2 / 2 个压缩包")
        w.wait_for(RESULT, Access.BUTTON)
        w.absent(PASSED)
        w.absent("已创建 2 / 2 个压缩包  ·  检查通过 2 个")
        for key, path in ((wc.VK_END, outputs[1]), (wc.VK_HOME, outputs[0])):
            w.key(key)
            row = "已创建   " + path.name
            require(detail(w, row, path) == row + "\n" + str(path),
                    "Creation state or selected file differs")
            w.absent(VERIFIED + "   " + path.name)

    with launch(exe, [], profile, out, result) as w:
        guard(w, exe, profile)
        tall(w, 1080)
        w.button("新建压缩包", Access.BUTTON)
        w.wait_for("开始压缩", Access.BUTTON)
        for src in files:
            add_path(w, src)
        click(w, "每个来源单独压缩")
        w.button("高级选项")
        w.wait_for("分卷大小", Access.EDIT)
        require(current(w, "格式") == "ZIP", "Expected ZIP")
        set_check(w, False, result)
        require(result["check_states"] == [1, 0], "Default verification did not switch off")
        w.shot("01-disabled")
        w.button("开始压缩", Access.BUTTON)
        w.wait_for("按计划创建", Access.BUTTON)
        for path in outputs:
            w.wait_for(path.name, Access.ENTRY)
        require(set(folder.iterdir()) == set(files), "Unexpected pre-publication")
        w.button("按计划创建", Access.BUTTON)
        w.ax.find("分别压缩  ·  2 个压缩包  ·  已完成", Access.BUTTON, timeout=45)
        require(set(folder.iterdir()) == set(files + outputs) and stamps(files) == sources,
                "Unexpected files after creation")
        result["published"] = published = stamps(outputs)
        w.button("任务", Access.BUTTON)
        w.button("详情", Access.BUTTON)
        original_rows(w)
        w.shot("02-original")
        copy_receipt(w, exe, profile, "03-copied", [outputs[0]])
        result["pasted_paths"] = pasted_sources(w, exe, profile, [outputs[0]], "04-paste")
        require(result["pasted_paths"] == [str(outputs[0])], "Copied another archive")
        for path, src in zip(outputs, files, strict=True):
            same_archive(path, {src.name: src.read_bytes()})

        w.button("任务", Access.BUTTON)
        w.button("详情", Access.BUTTON)
        original_rows(w)
        reach(w, "重新检查", Access.BUTTON)
        w.wait_for("完整性检查通过。")
        w.wait_for("路径  " + str(outputs[0]))
        w.wait_for("来源任务  分别压缩  ·  2 个压缩包")
        w.shot("05-recheck")
        reach(w, "查看原任务", Access.BUTTON)
        w.wait_for(f"最近单独复查  {outputs[0].name}  ·  已完成")
        original_rows(w)
        w.shot("06-linked")
        w.key(wc.VK_ESCAPE)
    require(set(root.iterdir()) == {folder, profile} and set(folder.iterdir()) == set(files + outputs)
            and stamps(files) == sources and stamps(outputs) == published, "Unexpected file changes")
    result.update(initial_states=["已创建"] * 2, contents_verified=True, rechecked=outputs[0].name,
                  original_states_unchanged=True, inputs_preserved=True, files_unchanged_after_probe=True)


CASES = {name: partial(exercise, name) for name in ("first", "last", "split", "missing", "rewritten")}

CASES["unchecked"] = unchecked

if __name__ == "__main__":
    if not ({"--help", "-h"} & set(sys.argv[1:])):
        preflight()
    raise SystemExit(main(CASES))
