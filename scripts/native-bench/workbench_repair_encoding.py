"""ZIP repair from history, a new input and a replaced source.

Use the private native workbench harness with its dedicated G: temp root.
All archives are generated, unencrypted and flat. Check the exact output
names and reject stale reviews even when the source path stays the same.
No input into system controls, extraction, links, clipboard or shell actions.
"""
from __future__ import annotations

import hashlib
from io import BytesIO
import zipfile

import win32con as wc

from browser import only
from creation_controls import seed
from workbench import Access, hosted_scratch, launch, main, require, until
from workbench_encoding_extract import choose
from workbench_encodings import CASES
from workbench_output import edit


CODEC, LABEL, STEM = CASES["big5"]
GOOD, BAD = [f"{n:02d}-{STEM}.txt" for n in (1, 2)]
PAYLOAD = b"retain only this independently verifiable plain text"
BROKEN = b"separate member for deliberate CRC mismatch"


def stamp(path):
    st = path.stat()
    data = path.read_bytes()
    require(st.st_ino and st.st_size == len(data), "Cannot verify the private ZIP identity")
    return dict(id=f"{st.st_dev}:{st.st_ino}", size=st.st_size, modified_ns=st.st_mtime_ns,
                sha256=hashlib.sha256(data).hexdigest())


def make_source(path):
    # Change equal-length ASCII placeholders in both headers. There is no
    # Unicode path extra or UTF-8 bit to override the reviewed code page.
    data = BytesIO()
    replacements = []
    with zipfile.ZipFile(data, "w", zipfile.ZIP_STORED) as z:
        for name, payload in ((GOOD, PAYLOAD), (BAD, BROKEN)):
            raw = name.encode(CODEC)
            require(name == raw.decode(CODEC) and b"/" not in raw and b"\\" not in raw,
                    "Expected flat reversible Big5 names")
            placeholder = name[:3] + "x" * len(STEM.encode(CODEC)) + ".txt"
            z.writestr(placeholder, payload)
            replacements.append((placeholder.encode("ascii"), raw))
    original = data.getvalue()
    for pattern, raw in replacements:
        require(len(pattern) == len(raw) and original.count(pattern) == 2,
                "Unexpected initial ZIP structure")
        original = original.replace(pattern, raw)
    require(original.count(BROKEN) == 1, "Missing unique text marker")
    damaged = original.replace(BROKEN, BROKEN.upper())
    with zipfile.ZipFile(BytesIO(damaged), metadata_encoding=CODEC) as z:
        require(z.namelist() == [GOOD, BAD] and z.read(GOOD) == PAYLOAD and z.testzip() == BAD,
                "Expected exactly one readable and one damaged member")
        require(all(not i.flag_bits and not i.extra for i in z.infolist()),
                "Fixture must not supply an independent filename hint")
    fallback = GOOD.encode(CODEC).decode("cp437")
    require(fallback != GOOD, "The two decodings must visibly differ")
    with path.open("xb") as stream:
        stream.write(damaged)
    return fallback


def open_failed_check(w, source):
    label = "检查完整性  ·  " + source.name
    w.button("任务", Access.BUTTON)

    def details_button():
        snapshot = w.ax.snapshot()
        if sum(i.name.startswith(label + "  ·  失败  ·  ") for i in snapshot) != 1:
            return None
        buttons = [i.name for i in snapshot if i.role == Access.BUTTON
                   and i.name in ("详情", "详情  ·  " + label)]
        return buttons[0] if len(buttons) == 1 else None

    until(details_button, "Failed check was not uniquely identified in job history")
    w.shot("04-history")
    button = details_button()
    require(button, "History changed before opening the reviewed check")
    w.button(button, Access.BUTTON)
    w.wait_for(label)
    w.wait_for("修复 ZIP…", Access.BUTTON)
    w.button("修复 ZIP…", Access.BUTTON)
    w.wait_for("损坏的压缩包", Access.EDIT)
    w.wait_for("修复后保存为", Access.EDIT)
    w.wait_for("开始恢复", Access.BUTTON)
    w.shot("05-repair")


def history(exe, root, out, result):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and not any(root.iterdir()), "Expected a new private G: workbench fixture")
    source, peer, profile = root/"problem.zip", root/"peer.zip", root/"profile"
    repaired = root/"problem - 已修复.zip"
    fallback = make_source(source)
    with zipfile.ZipFile(peer, "x", zipfile.ZIP_STORED) as z:
        z.writestr("peer.txt", b"another tab must not supply the filename encoding")
    seed(profile, reduceMotion=True)
    inputs = (source, peer)
    before = {p.name: stamp(p) for p in inputs}
    result.update(encoding=CODEC, expected_name=GOOD, cp437_name=fallback, inputs=before)
    try:
        with launch(exe, [source, peer], profile, out, result) as w:
            w.app.check(w.hwnd)
            require(w.app.exe == exe.resolve() and w.app.profile == profile.resolve()
                    and w.record["desktop"].startswith("QzBench")
                    and not w.record["webview_instrumented"]
                    and (profile/".qing-bench").read_bytes() == b"isolated-v1",
                    "Private native desktop was not confirmed")
            w.wait_for(peer.name, Access.TAB)
            w.button(source.name, Access.TAB)
            choose(w, LABEL, [GOOD, BAD])
            w.button("检查", Access.BUTTON)
            w.wait_for("检查完整性  ·  " + source.name)
            w.wait_for("修复 ZIP…", Access.BUTTON)
            w.shot("02-failed")
            w.key(wc.VK_ESCAPE)
            only(w, GOOD, BAD)
            w.button(peer.name, Access.TAB)
            only(w, "peer.txt")
            w.shot("03-peer")
            open_failed_check(w, source)
            require(set(root.iterdir()) == {source, peer, profile}, "Unexpected output before Repair")
            w.button("开始恢复", Access.BUTTON)
            w.wait_for("已恢复 1 项  ·  跳过 1 条记录")
            w.wait_for("原包  已保留")
            w.wait_for("跳过    大小或 CRC 不符", Access.ENTRY)
            w.wait_for("打开修复包", Access.BUTTON)
            w.shot("06-recovered")
            result["output"] = stamp(repaired)
            result["reported"] = [i.name for i in w.ax.snapshot()
                                  if i.role == Access.ENTRY and i.name.startswith("已恢复    ")]
            # Read the new file as an ordinary recipient would, with no
            # metadata_encoding override. Capture every observation before
            # requiring the original name, so failures identify the fallback.
            with zipfile.ZipFile(repaired) as z:
                members = z.infolist()
                require(len(members) == 1 and z.testzip() is None, "Invalid repaired ZIP")
                member = members[0]
                data = z.read(member)
                result.update(actual_name=member.filename, utf8_flag=bool(member.flag_bits & 0x800),
                              cp437_fallback=member.filename == fallback, payload_ok=data == PAYLOAD)
            require(result["payload_ok"], "Recovered the wrong source or bytes")
            require(result["actual_name"] == GOOD and result["reported"] == ["已恢复    " + GOOD],
                    f"CP950 was lost on the history route: {result['actual_name']!r}, "
                    f"receipt {result['reported']!r}")
            w.button("打开修复包", Access.BUTTON)
            w.wait_for(repaired.name, Access.TAB)
            only(w, GOOD)
            w.shot("07-reopened")
            require(stamp(repaired) == result["output"], "Reopening changed the recovered ZIP")
    finally:
        result["after"] = {p.name: stamp(p) for p in inputs}
        require(result["after"] == before, "Repair changed an input ZIP")
        require(set(root.iterdir()) <= {source, peer, profile, repaired}, "Unrelated file created")


def new_source(exe, root, out, result):
    a, b = root/"first.zip", root/"second.zip"
    make_source(a)
    make_source(b)
    before = {p.name: stamp(p) for p in (a, b)}
    profile = root/"profile"
    seed(profile, reduceMotion=True)
    with launch(exe, [a], profile, out, result) as w:
        choose(w, LABEL, [GOOD, BAD])
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("修复 ZIP…", Access.MENU)
        w.wait_for("未标记的文件名 " + LABEL)
        edit(w, "损坏的压缩包", str(b), str(a))
        w.wait_for("未标记的文件名 ZIP 默认值（CP437）")
        w.shot("02-reset")
        w.button("未标记的文件名 ZIP 默认值（CP437）")
        w.button("其他代码页…", Access.MENU)
        edit(w, "代码页编号", "65536", "")
        w.button("开始恢复")
        w.wait_for("请填写有效的 Windows 文件名代码页，如 936。")
        w.shot("03-invalid")
        require(set(root.iterdir()) == {a, b, profile}, "Invalid input created a file")
        edit(w, "代码页编号", "950", "65536")
        w.button("开始恢复")
        w.wait_for("打开修复包")
        w.wait_for("已恢复    " + GOOD, Access.ENTRY)
        w.shot("04-custom")
        repaired = root/"second - 已修复.zip"
        with zipfile.ZipFile(repaired) as archive:
            require(archive.namelist() == [GOOD] and archive.read(GOOD) == PAYLOAD
                    and archive.testzip() is None, "Custom page was not honored")
        require(set(root.iterdir()) == {a, b, profile, repaired}, "Unexpected repair output")
    require({p.name: stamp(p) for p in (a, b)} == before, "Originals changed")
    result.update(custom_page=950, reset=True, rejected_invalid=True, originals=before,
                  recovered=stamp(repaired))


def changed(exe, root, out, result):
    source, profile = root/"current.zip", root/"profile"
    make_source(source)
    before = stamp(source)
    seed(profile, reduceMotion=True)
    with launch(exe, [source], profile, out, result) as w:
        choose(w, LABEL, [GOOD, BAD])
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("修复 ZIP…", Access.MENU)
        w.wait_for("未标记的文件名 " + LABEL)
        require(stamp(source) == before, "Inputs changed before the fixture edit")
        # Replace only this test's generated, ordinary ZIP, using a new name
        # for the previous copy so the two versions can both be verified.
        original = root/"before.zip"
        source.rename(original)
        with zipfile.ZipFile(source, "x") as z:
            z.writestr("unreviewed.txt", b"new archive, not approved for recovery")
        after = stamp(source)
        w.button("开始恢复")
        w.wait_for("原包版本已变化。请从刷新后的标签重新发起修复，或另选来源。")
        w.absent("打开修复包")
        w.shot("02-stale")
        w.button("调整恢复设置…")
        w.wait_for("未标记的文件名 " + LABEL)
        w.button("开始恢复")
        w.wait_for("原包版本已变化。请从刷新后的标签重新发起修复，或另选来源。")
        w.shot("03-retry-stale")
    require(set(root.iterdir()) == {original, source, profile}, "Published unreviewed input")
    require(stamp(original) == before and stamp(source) == after, "Unexpected input change")
    result.update(original=before, replacement=after, stale_rejected_twice=True)


if __name__ == "__main__":
    raise SystemExit(main({f.__name__: f for f in (history, new_source, changed)}))
