"""Private native workbench only. B09, N01 and T01. Audited Release siblings required.

No system input or clipboard. A generated credential is used only for its own
disposable fixture. No screenshots of prompts, failed trials or retries.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import random
import re
import secrets
import subprocess
import sys
import tempfile
import time
import zipfile
import zlib

import win32con as wc

from host import digest, environment
from native_images import release_cli
from workbench import Access, ROOT, archive, launch, main, require, until
from workbench_focus_windows import characters, expect_focus
from workbench_many_results import stamps, tall
from workbench_properties import archive_properties
from workbench_protected_fields import metadata
from workbench_sessions import tabs
from workbench_tools import benchmark
from workbench_vault import checked, launch as protected_launch, protected, type_known

EVIDENCE = (ROOT / "evidence").resolve(strict=True)
NATIVE = ("qing-zip.exe", "qzip.exe", "qzip-worker.exe", "runtime/7zip/7z.exe",
          "runtime/7zip/7z.dll")
PARTIAL = "只读取到部分属性。"


def preflight():
    parser = argparse.ArgumentParser(add_help=False, allow_abbrev=False)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args, _ = parser.parse_known_args()
    out = args.out.resolve()
    require(out.is_relative_to(EVIDENCE) and not out.exists(), "Use a fresh evidence location")
    for key in ("TEMP", "TMP", "TMPDIR"):
        require(os.environ.get(key) and
                Path(os.environ[key]).resolve(strict=True).is_relative_to(EVIDENCE),
                "Only dedicated evidence scratch directories are supported")
    require(Path(tempfile.gettempdir()).resolve(strict=True).is_relative_to(EVIDENCE),
            "Unexpected temporary root")


def fresh(exe, root, result):
    require(root.resolve(strict=True) == root
            and root.name.startswith("qing-native-") and root.is_relative_to(EVIDENCE)
            and not any(root.iterdir()), "Not a new private worktree fixture")
    dist = (ROOT / "dist").resolve(strict=True)
    package = exe.parent
    require(package.is_relative_to(dist) and exe.name == "qing-zip.exe",
            "Only locally built, reviewed portable releases")
    manifest = package.parent / "build.json"
    build = json.loads(manifest.read_text(encoding="utf-8-sig"))
    require(not build["dirty"] and build["start_commit"] == build["end_commit"],
            "Use a clean, stable build")
    for name in NATIVE:
        require(digest(package / name) == build["files"][name], "Release image mismatch: " + name)
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Missing private profile support")
    result.update(commit=build["start_commit"], manifest_sha256=digest(manifest),
                  cli_sha256=build["files"]["qzip.exe"])


def guard(w, profile):
    w.app.check(w.hwnd)
    require(w.app.pid == w.record["pid"] and w.app.profile == profile.resolve()
            and re.fullmatch("QzBench[0-9a-f]{32}", w.record["desktop"])
            and not w.record["webview_instrumented"]
            and (profile / ".qing-bench").read_bytes() == b"isolated-v1",
            "Private desktop ownership, PID or vault isolation mismatch")


def build_7z(exe, root, folder, target, inputs, *, known=None, part=None):
    require(not target.exists() and all(p.is_file() for p in inputs), "Bad fixture layout")
    command = [release_cli(exe), "create", target, *inputs,
               "--format", "7z", "--method", "LZMA2", "--threads", "1"]
    if part:
        command += ["--solid", "--volume", str(part)]
    data = b""
    if known:
        command += ["--header-encryption", "--password-stdin"]
        require(known not in subprocess.list2cmdline(command), "Unexpected fixture arguments")
        data = (known + "\n").encode("ascii")
    response = subprocess.run(command, input=data, capture_output=True, timeout=40,
                              cwd=root, env=environment(folder, False, {}),
                              creationflags=subprocess.CREATE_NO_WINDOW)
    require(response.returncode == 0, "Could not build private 7z")
    if known:
        require(target.is_file() and known.encode() not in response.stdout + response.stderr,
                "Unexpected credential output or no archive")
        checked(folder, known, False)


def scroll_to_line(w, text, stem):
    # Capture the relevant viewport instead of relying on offscreen UIA nodes.
    for _ in range(18):
        node = w.wait_for(text)
        height = w.app.info(w.hwnd)["client"][3]
        scale = w.input.scale
        if node.rect[1] > 95 * scale and node.rect[3] < height - 80 * scale:
            w.shot(stem)
            return
        w.wheel(-2 if node.rect[1] <= 95 * scale else 2)
    raise TimeoutError("Requested property remained outside the form body")


def solid_split(exe, root, out, result):
    fresh(exe, root, result)
    builder, profile = root / "builder", root / "profile"
    block = 16 * 1024
    inputs = [root / "alpha.bin", root / "beta.bin"]
    for i, path in enumerate(inputs):
        with path.open("xb") as src:
            src.write(random.Random(750 + i).randbytes(20_000 + i))
    original = stamps(inputs)
    build_7z(exe, root, builder, root / "paired.7z", inputs, part=block)
    parts = sorted(root.glob("paired.7z.*"))
    require(2 <= len(parts) <= 4 and
            parts == [root / f"paired.7z.{n:03d}" for n in range(1, len(parts) + 1)],
            "Expected a contiguous 7z family")
    sizes = [p.stat().st_size for p in parts]
    require(sizes[:-1] == [block] * (len(parts) - 1) and 0 < sizes[-1] <= block,
            "Unexpected volume lengths")
    raw = b"".join(p.read_bytes() for p in parts)
    offset, length = (int.from_bytes(raw[n:n+8], "little") for n in (12, 20))
    require(raw.startswith(b"7z\xbc\xaf\x27\x1c") and 32 + offset + length == len(raw)
            and length > 0 and zlib.crc32(raw[12:32]) == int.from_bytes(raw[8:12], "little")
            and zlib.crc32(raw[32+offset:]) == int.from_bytes(raw[28:32], "little"),
            "Split 7z header extent or checksum mismatch")
    frozen = stamps(parts)
    result.update(parts=frozen, sizes=sizes, total=sum(sizes))
    with launch(exe, [parts[0]], profile, out, result) as w:
        guard(w, profile)
        tall(w, 1000)
        for path in inputs:
            w.wait_for(path.name, Access.ENTRY)
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("压缩包属性", Access.MENU)
        w.wait_for("压缩包路径  " + str(parts[0]))
        w.wait_for("文件  2 个文件，0 个显式文件夹")
        w.wait_for("已知大小  40001 字节")
        w.wait_for(f"当前文件大小  {sizes[0]} 字节")
        w.wait_for("第 2 层")
        w.absent(PARTIAL)
        names = [i.name for i in w.ax.snapshot()]
        headings = [s for s in names if re.fullmatch(r"第 \d+ 层", s)]
        require(headings == ["第 1 层", "第 2 层"], "Expected exactly two ordered layers")
        start, middle = map(names.index, headings)
        keys = ("格式", "物理大小", "总物理大小", "固实", "块数", "卷数", "分卷", "偏移")
        def selected(lines):
            return [s for s in lines if s.partition("  ")[0] in keys]
        outer, inner = selected(names[start:middle]), selected(names[middle:])
        result.update(wrapper=outer, payload=inner)
        for layer, expected in (
            (outer, ["格式  split", f"卷数  {len(parts)}", f"物理大小  {sizes[0]} 字节",
                     f"总物理大小  {sum(sizes)} 字节"]),
            (inner, ["格式  7z", "固实  是", "块数  1", f"物理大小  {sum(sizes)} 字节"]),
        ):
            actual = [s.lower() for s in layer]
            require(all(actual.count(s) == 1 for s in expected), f"Wrong layer: {layer}")
        scroll_to_line(w, f"总物理大小  {sum(sizes)} 字节", "01-split")
        scroll_to_line(w, "固实  是", "02-solid")
        w.key(wc.VK_ESCAPE)
        w.wait_for(inputs[0].name, Access.ENTRY)
    require(stamps(inputs) == original and stamps(parts) == frozen and
            set(root.iterdir()) == {*inputs, *parts, builder, profile},
            "Property query changed a source, part or directory")
    result.update(unchanged=True, ordered_layers=True)


def partial_header(exe, root, out, result):
    fresh(exe, root, result)
    source, profile = root / "ordinary.zip", root / "profile"
    with zipfile.ZipFile(source, "x") as z:
        z.writestr("note.txt", b"abc")
        z.comment = b"release notes\r\nsecond line"
    frozen = stamps([source])
    with launch(exe, [source], profile, out, result) as w:
        guard(w, profile)
        w.wait_for("note.txt", Access.ENTRY)
        w.button(*archive_properties(w))
        w.wait_for("压缩包路径  " + str(source))
        w.wait_for("已知大小  3 字节")
        w.wait_for(f"当前文件大小  {source.stat().st_size} 字节")
        w.wait_for("第 1 层")
        w.wait_for(PARTIAL)
        names = [i.name for i in w.ax.snapshot()]
        require(sum(s.lower() == "格式  zip" for s in names) == 1
                and "第 2 层" not in names, "Unexpected partial header")
        w.shot("01-partial")
        w.key(wc.VK_ESCAPE)
        w.wait_for("note.txt", Access.ENTRY)
    require(stamps([source]) == frozen and set(root.iterdir()) == {source, profile},
            "Reading the comment changed the input")
    result.update(original=frozen, partial=True)


def layers(exe, root, out, result):
    fresh(exe, root, result)
    profile, builder, seed = root / "profile", root / "builder", root / "seed"
    seed.mkdir()
    member, inner, outer = seed / "letter.txt", seed / "inside.7z", root / "outside.7z"
    with member.open("xb") as src:
        src.write(b"An ordinary synthetic letter.")
    first, second = "a" + secrets.token_hex(16), "b" + secrets.token_hex(16)
    build_7z(exe, root, builder, inner, [member], known=second)
    build_7z(exe, root, builder, outer, [inner], known=first)
    frozen = stamps([member, inner, outer])
    submitted = []

    def answer(w, owner, expected, value):
        guard(w, profile)
        w.wait_for("需要密码")
        w.wait_for("压缩包  " + owner.name)
        w.absent(expected.name)
        metadata(w, "密码", Access.EDIT, protected=True)
        w.absent("上次未能完成验证，请核对密码和压缩包完整性。")
        require(owner.name not in submitted, "No repeated entries")
        submitted.append(owner.name)
        type_known(w, "密码", value)
        w.button("继续", Access.BUTTON)
        w.wait_for(expected.name, Access.ENTRY)
        w.absent("需要密码")
        w.absent("密码")

    with protected_launch(exe, [outer], profile, out, result) as w:
        answer(w, outer, inner, first)
        tabs(w, [outer.name])
        w.button(inner.name, Access.ENTRY)
        w.submit()
        answer(w, inner, member, second)
        tabs(w, [outer.name, inner.name])
        # A single encrypted file is a positive counterexample to the earlier
        # all-clear summaries. Do not open, extract or copy the selected file.
        w.button(member.name, Access.ENTRY)
        w.button("选中项的更多操作", Access.BUTTON)
        w.button("属性", Access.MENU)
        w.wait_for("内层压缩包  " + inner.name)
        w.wait_for("包内路径  " + member.name)
        w.wait_for("加密  是")
        w.wait_for("加密项  1")
        w.wait_for(f"已知大小  {member.stat().st_size} 字节")
        w.shot("01-encrypted")
        w.key(wc.VK_ESCAPE)
        w.button(outer.name, Access.TAB)
        w.wait_for(inner.name, Access.ENTRY)
        # Different entry point, same already-open child. No third submission.
        w.button(inner.name, Access.ENTRY)
        w.button("选中项的更多操作", Access.BUTTON)
        w.button("作为压缩包打开", Access.MENU)
        w.wait_for(member.name, Access.ENTRY)
        w.absent("需要密码")
        w.absent("密码")
        tabs(w, [outer.name, inner.name])
        w.shot("02-reused")
        w.key(wc.VK_F4)
        w.wait_for(inner.name, Access.ENTRY)
        tabs(w, [outer.name])
        # A fresh open must ask for the child's own credential again.
        # Cancel the blank prompt. Never supply a second value.
        w.button(inner.name, Access.ENTRY)
        w.submit()
        w.wait_for("需要密码")
        w.wait_for("压缩包  " + inner.name)
        metadata(w, "密码", Access.EDIT, protected=True)
        w.absent("上次未能完成验证，请核对密码和压缩包完整性。")
        w.key(wc.VK_ESCAPE)
        w.wait_for(inner.name, Access.ENTRY)
        w.absent("需要密码")
        tabs(w, [outer.name])
        w.shot("03-return")
    recent = profile / "local/qing-zip/native/settings-v1.json"
    require(json.loads(recent.read_text(encoding="utf8"))["preferences"]["recent"] == [str(outer)],
            "Unexpected private recent path")
    for value in (first, second):
        checked(profile, value, False)
        checked(builder, value, False)
        require(value not in json.dumps(result), "Unexpected test data in report")
    require(stamps([member, inner, outer]) == frozen and set(seed.iterdir()) == {member, inner}
            and set(root.iterdir()) == {profile, builder, seed, outer},
            "Nested browsing changed the fixture")
    result.update(known_submissions=submitted, reused_child=True, encrypted_items=1,
                  prompted_after_close=True, cancelled_without_entry=True,
                  outer_only_recent=True, unchanged=True)


def cancel_switch(exe, root, out, result):
    fresh(exe, root, result)
    profile = root / "profile"
    a, b = root / "alpha.zip", root / "beta.zip"
    selected = "selected.txt"
    marker = "Only the beta tab owns this exact preview."
    for path, data in ((a, b"Alpha is a different target."), (b, marker.encode())):
        with path.open("xb") as stream:
            stream.write(archive({"first.txt": b"not the cursor", selected: data}))
    frozen = stamps([a, b])
    label = "引擎基准测试"
    cancel_labels = {"取消", "取消  ·  " + label}
    with launch(exe, [a, b], profile, out, result) as w:
        guard(w, profile)
        tabs(w, [a.name, b.name])
        w.button(a.name, Access.TAB)
        w.wait_for(selected, Access.ENTRY)
        w.button("工具箱", Access.BUTTON)
        # On short displays the last row of tools starts below the viewport.
        w.button("搜索工具", Access.EDIT)
        characters(w, "搜索工具", "性能测试")
        w.wait_for("找到 1 个工具")
        benchmark(w, 20)  # existing one-thread, minimum-dictionary scenario
        w.button("转到后台", Access.BUTTON)
        w.button(b.name, Access.TAB)
        w.button(selected, Access.ENTRY)
        expect_focus(w, selected)
        until(lambda: len(w.app.pids()) > 1, "Benchmark worker not observed", 5)
        w.button("任务", Access.BUTTON)

        def active():
            nodes = w.ax.snapshot()
            return (any(i.name.startswith(label + "  ·  ") and "已用 " in i.name for i in nodes)
                    and len([i for i in nodes if i.role == Access.BUTTON
                             and i.name in cancel_labels]) == 1)

        until(active, "No single active benchmark to cancel")
        w.shot("03-background", .01)
        targets = [i.name for i in w.ax.snapshot()
                   if i.role == Access.BUTTON and i.name in cancel_labels]
        require(len(targets) == 1 and len(w.app.pids()) > 1, "Cancellation raced completion")
        guard(w, profile)
        t0 = time.monotonic()
        w.button(targets[0], Access.BUTTON)
        after = w.ax.snapshot()
        result.update(worker_at_cancel=True, pending_observed=any(
            "正在取消" in n.name and label in n.name for n in after))
        w.button(b.name, Access.TAB)
        w.button(selected, Access.ENTRY)
        expect_focus(w, selected)
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("文件校验值", Access.MENU)
        w.wait_for("比对值", Access.EDIT)
        w.wait_for("文件  " + b.name, Access.ENTRY)
        w.absent("文件  " + a.name)
        w.button("比对值", Access.EDIT)
        expect_focus(w, "比对值")
        result["worker_during_second_tool"] = len(w.app.pids()) > 1
        until(lambda: len(w.app.pids()) == 1, "Old tool worker did not exit", 20)
        result["exit_observed_by_ms"] = round(1000 * (time.monotonic() - t0), 2)
        # A late foreground sheet would replace this tool or its keyboard target.
        time.sleep(.55)
        w.wait_for("文件  " + b.name, Access.ENTRY)
        w.wait_for("比对值", Access.EDIT)
        expect_focus(w, "比对值")
        w.shot("04-current")
        w.key(wc.VK_ESCAPE)
        expect_focus(w, selected)
        w.key(wc.VK_SPACE)
        w.wait_for(marker)
        w.shot("05-beta-keyboard")
        w.key(wc.VK_ESCAPE)
        w.button("任务", Access.BUTTON)

        def ended():
            nodes = w.ax.snapshot()
            return (sum(n.name.startswith(label + "  ·  已取消  ·  ") for n in nodes) == 1
                    and not any(n.name.startswith(label + "  ·  已完成")
                                or "正在取消" in n.name or n.name in cancel_labels
                                or "MIPS" in n.name for n in nodes))

        until(ended, "Missing unique terminal cancellation or a stale action", 8)
        w.shot("06-cancelled")
    require(stamps([a, b]) == frozen and set(root.iterdir()) == {a, b, profile},
            "Switching interrupted tools changed the archives")
    result.update(cancelled=True, keyboard_target=b.name, unchanged=True)


CASES = dict(solid_split=solid_split, partial_header=partial_header, layers=protected(layers),
             cancel_switch=cancel_switch)

if __name__ == "__main__":
    if not ({"-h", "--help"} & set(sys.argv[1:])):
        preflight()
    raise SystemExit(main(CASES))
