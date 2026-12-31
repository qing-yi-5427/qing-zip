"""Verify edits of explicitly decoded ZIP names, including protective refusal.

Each case owns one synthetic, initially unflagged ZIP and a disposable profile.
Use the app's private desktop and send ASCII input only to its focused editor.
Independently verify all decoded names, content and CRCs after each operation.
"""
from __future__ import annotations

import hashlib
import time
import zipfile
from io import BytesIO

from browser import entries, only
from creation_controls import seed
from workbench import Access, launch, main, require, until
from workbench_encoding_extract import KINDS, choose
from workbench_encodings import CASES, open_settings, sample
from workbench_focus import focus

RENAMED = "renamed.txt"
EDITOR = "包内完整名称"
REFUSAL = "更新后自动识别的文件名会改变，已保留原压缩包。请先解压并新建压缩包。"


def identity(path):
    stat = path.stat()
    require(stat.st_ino != 0, "Cannot verify file identity")
    return dict(device=str(stat.st_dev), file_id=f"{stat.st_ino:032x}",
                size=stat.st_size, modified_ns=stat.st_mtime_ns)


def inspect(path, codec, expected):
    # A valid UTF-8 flag takes precedence over metadata_encoding. The writer
    # may preserve legacy bytes or legitimately flag a new name as UTF-8.
    before = identity(path)
    content = path.read_bytes()
    require(before == identity(path) and len(content) == before["size"],
            "ZIP changed during independent verification")
    members = []
    with zipfile.ZipFile(BytesIO(content), metadata_encoding=codec) as archive:
        require(sorted(archive.namelist()) == sorted(expected),
                f"Unexpected ZIP members: {archive.namelist()}")
        for info in archive.infolist():
            data = archive.read(info)  # Also verifies the local name and CRC.
            require(data == expected[info.filename], f"Data changed for {info.filename}")
            members.append(dict(name=info.filename, utf8=bool(info.flag_bits & 0x800),
                                crc=f"{info.CRC:08x}", sha256=hashlib.sha256(data).hexdigest()))
    return dict(identity=before, sha256=hashlib.sha256(content).hexdigest(), members=members)


def automatic(w, count):
    until(lambda: len(entries(w)) == count, "Initial ZIP listing did not settle")
    # The initial listing can be published before the first fit-to-screen
    # resize. Require the toolbar to settle before sending a pointer click.
    def stable_menu():
        before = w.ax.point("压缩包更多操作", Access.BUTTON)
        time.sleep(max(.2, w.functional_delay))
        return before == w.ax.point("压缩包更多操作", Access.BUTTON)
    until(stable_menu, "Unstable archive toolbar")
    names = [name for name, _ in entries(w)]
    require(len(names) == count, "Unstable ZIP listing")
    return names


def selected_action(w, name, action):
    w.button(name, Access.ENTRY)
    w.button("选中项的更多操作", Access.BUTTON)
    w.button(action, Access.MENU)


def still_selected(w, label, expected, survivor):
    open_settings(w)
    w.wait_for("仅当前压缩包 " + label)
    w.wait_for(survivor, 50020)
    w.button("取消", Access.BUTTON)
    only(w, *expected)


def rename(w, name):
    selected_action(w, name, "重命名…")
    w.wait_for(EDITOR, Access.EDIT)
    until(lambda: focus(w) == [EDITOR], "Rename field lacks focus", 2)
    w.input.text(RENAMED)
    w.record["actions"].append(["rename-to", RENAMED])
    w.shot("02-rename")
    w.button("保存名称", Access.BUTTON)


def delete(w, name, path, codec, expected, before):
    selected_action(w, name, "删除…")
    w.wait_for("确认删除", Access.BUTTON)
    w.wait_for(f"将从“{path.name}”中删除 1 个文件。")
    only(w, "文件  " + name)
    w.shot("04-review")
    require(inspect(path, codec, expected) == before, "Review modified the ZIP")
    w.button("确认删除", Access.BUTTON)


def check_refusal(w, action, path, codec, expected, result):
    title = ("删除包内条目" if action == "delete" else "重命名") + "  ·  " + path.name
    w.wait_for(REFUSAL)
    labels = [item.name for item in w.ax.snapshot()]
    require(title in labels and REFUSAL in labels and any(x.startswith("状态  失败") for x in labels),
            "Expected the exact filename safety error for the requested operation")
    result["refusal"] = dict(operation=action, title=title, message=REFUSAL)
    w.shot("05-protected")
    stages = result["stages"]
    stages["refused"] = inspect(path, codec, expected)
    require(stages["refused"] == stages["initial"], "Refusal changed the original ZIP")
    w.button("关闭", Access.BUTTON)
    only(w, *expected)


def edit_case(kind, guard=None):
    codec, label, stem = CASES[kind]
    # The legacy GUI fixture checks auto-detection of 報告. Keep the ambiguous
    # 測試 fixture unchanged for separate, mandatory negative cases.
    if kind == "big5" and not guard:
        stem = "報告"

    def check(exe, root, out, result):
        path = root / (kind + ".zip")
        profile = root / "profile"
        seed(profile, reduceMotion=True)
        names, markers, original = sample(path, codec, stem, 3)
        expected = {n: marker.encode("ascii") for n, marker in zip(names, markers)}
        stages = result["stages"] = {"initial": inspect(path, codec, expected)}
        result.update(codec=codec, label=label, stem=stem, expected_refusal=guard)
        require(stages["initial"]["sha256"] == original, "Initial ZIP changed")
        with launch(exe, [path], profile, out, result) as w:
            result["automatic"] = automatic(w, len(names))
            if kind == "big5" and not guard:
                require(result["automatic"] == sorted(names), "Unexpected Big5 auto-detection")
            choose(w, label, names)
            require(inspect(path, codec, expected) == stages["initial"], "Encoding choice wrote ZIP")
            if guard != "delete":
                result["rename"] = names[0]
                rename(w, names[0])
                if not guard:
                    expected[RENAMED] = expected.pop(names[0])
                    only(w, *expected)
                    stages["renamed"] = inspect(path, codec, expected)
                    still_selected(w, label, expected, names[2])
                    w.shot("03-renamed")

            if guard != "rename":
                result["delete"] = names[1]
                delete(w, names[1], path, codec, expected, stages["initial" if guard else "renamed"])
            if guard:
                check_refusal(w, guard, path, codec, expected, result)
            else:
                del expected[names[1]]
                only(w, *expected)
                stages["deleted"] = inspect(path, codec, expected)
            still_selected(w, label, expected, names[2])
            w.shot("05-retained" if guard else "05-deleted")

        # Compare automatic projections before reapplying the explicit page.
        # The protected case must still match its original (possibly ambiguous)
        # automatic listing. Every successful edit must reopen unambiguously.
        with launch(exe, [path], profile, out, result) as w:
            result["reopen_automatic"] = automatic(w, len(expected))
            require(result["reopen_automatic"] == (result["automatic"] if guard else sorted(expected)),
                    "Automatic reopening changed the expected names")
            open_settings(w)
            w.button("仅当前压缩包 自动识别")
            w.button(label, Access.MENU)
            w.wait_for(names[2], 50020)
            w.button("应用", Access.BUTTON)
            only(w, *expected)
            still_selected(w, label, expected, names[2])
            w.shot("06-reopened")
        stages["reopened"] = inspect(path, codec, expected)
        require(stages["reopened"] == stages["initial" if guard else "deleted"],
                "Reopening changed file identity, content or names")

    return check


if __name__ == "__main__":
    cases = {kind: edit_case(kind) for kind in KINDS}
    cases.update(big5_rename_guard=edit_case("big5", "rename"),
                 big5_delete_guard=edit_case("big5", "delete"))
    raise SystemExit(main(cases))
