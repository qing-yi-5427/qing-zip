"""Copy complete extraction receipts into the app's private text slot.

Requires QING_TEST_PRIVATE_TEXT_SHA256 for a reviewed isolated native build.
The app's own edit menu pastes into a second, disposable ZIP comment. Read
the resulting bytes independently. Never call or inspect a system clipboard.
"""
from functools import partial
from hashlib import sha256

import win32con as wc

from creation_controls import seed
from workbench import Access, ROOT, archive, launch, main, require, same_archive, until
from workbench_changes import DOCUMENT, comment_body, review
from workbench_edit_menu import choose, menu
from workbench_many_results import put, stamps, tall
from workbench_preview_selection import verify_private


COUNT = 13
POLICIES = {"skip": "跳过已有文件", "rename": "为新文件改名"}
CARRIER = {DOCUMENT: b"Only the comment may change."}
SAVED = "first-save.txt"
COPY = "复制任务详情"


def fixture(root, policy):
    require(root.drive.upper() == "G:" and root.name.startswith("qing-native-")
            and root.resolve() == root and root.is_relative_to((ROOT/"evidence").resolve())
            and not any(root.iterdir()), "Use a new private G: worktree evidence directory")
    profile, sample, carrier = root/"profile", root/"input.zip", root/"copy-report.zip"
    seed(profile, overwrite=policy, sameFolder=False, deepExtract=False, reduceMotion=True,
         openAfter=False, closeAfter=False)
    folder = root/"docs"
    folder.mkdir()
    # Force a second suffix on the first conflict. The report must identify
    # the real destination, not just the first candidate or the ZIP member.
    reserved = folder/"report-01 (1).txt"
    put(reserved, b"Do not replace this file.")
    source = {SAVED: b"Created by both policies."}
    existing, outputs, rows = [sample, reserved], {root/SAVED: source[SAVED]}, {}
    for n in range(1, COUNT + 1):
        old = folder/f"report-{n:02}.txt"
        member = old.relative_to(root).as_posix()
        put(old, f"Local copy {n:02}".encode())
        existing.append(old)
        source[member] = f"ZIP copy {n:02}".encode()
        if policy == "skip":
            rows["跳过条目    " + old.name] = (str(old), "包内    " + member)
        else:
            new = folder/f"{old.stem} ({2 if n == 1 else 1}).txt"
            rows["保留两份    " + new.name] = (str(new), "原目标    " + str(old))
            outputs[new] = source[member]
    put(sample, archive(source))
    put(carrier, archive(CARRIER))
    return profile, sample, carrier, source, existing, outputs, rows


def extract(w, sample, carrier, source, policy):
    w.wait_for(carrier.name, Access.TAB)
    w.button(sample.name, Access.TAB)
    w.wait_for(SAVED, Access.ENTRY)
    tall(w, 1100)
    w.button("解压到", Access.BUTTON)
    w.wait_for("预计位置  " + str(sample.parent))
    w.wait_for("同名文件 " + POLICIES[policy])
    w.shot("01-policy")
    w.button("解压", Access.BUTTON)
    until(lambda: (sample.parent/SAVED).read_bytes() == source[SAVED], "Missing ordinary output")
    title = "解压  ·  " + sample.name
    if policy == "skip":
        w.wait_for("仅重试已跳过的项目", Access.BUTTON)
        status = "部分完成"
    else:
        w.button("任务", Access.BUTTON)
        until(lambda: sum(i.name.startswith(title + "  ·  已完成  ·  ") for i in w.ax.snapshot()) == 1,
              "Expected exactly one completed extraction")
        w.button("详情", Access.BUTTON)
        status = "已完成"
    w.wait_for(COPY, Access.BUTTON)
    w.wait_for("原包  已保留")
    w.wait_for("跳过  " + str(COUNT if policy == "skip" else 0))
    w.wait_for("自动改名  " + str(COUNT if policy == "rename" else 0))
    phase = [i.name.removeprefix("状态  ") for i in w.ax.snapshot()
             if i.name.startswith("状态  " + status + "  ·  ")]
    require(len(phase) == 1, "Expected one settled extraction status")
    return title, phase[0]


def visible(w, expected):
    return [i.name for i in w.ax.snapshot() if i.role == Access.ENTRY and i.name in expected]


def walk(w, expected, first):
    # Rename completion order can vary. Check each path independently, then
    # use the actual UI order to audit the copy made before scrolling.
    order = []

    def selected():
        controls = w.ax.snapshot()
        rows = [i.name for i in controls if i.role == Access.ENTRY]
        details = [i.name for i in controls if i.role != Access.ENTRY
                   and i.name.partition("\n")[0] in expected]
        if len(details) != 1:
            return False
        entry = details[0].partition("\n")[0]
        if entry in order or rows.count(entry) != 1:
            return False
        require(details[0] == "\n".join((entry, *expected[entry])),
                f"Different selected path or origin: {details[0]!r}")
        order.append(entry)
        return True

    for n in range(COUNT):
        w.key(wc.VK_DOWN if n else wc.VK_HOME)
        until(selected, f"Missing selected detail at row {n + 1}")
    last = visible(w, expected)
    require(set(order) == set(expected) and order[0] in first and order[-1] not in first
            and order[0] not in last and order[-1] in last, "No distinct first and last pages")
    w.shot("03-bottom")
    return order


def inspect_copy(raw, header, rows, order):
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        text = raw.decode("mbcs", errors="strict")
    lines = text.split("\r\n")
    entries = [line for label in order for line in (label, *rows[label])]
    prefix = lines[:-len(entries)]
    require(prefix[:2] == header[:2] and all(prefix.count(line) == 1 for line in header)
            and not any(line.startswith(("跳过条目", "保留两份", "未关联条目")) for line in prefix),
            f"Missing or duplicate receipt fields: {prefix!r}")
    require(lines[len(prefix):] == entries, "Copied paths, member names or order differ from receipt")
    return dict(copied_sha256=sha256(raw).hexdigest(), copied_bytes=len(raw), header=prefix,
                entries=[dict(label=k, target=rows[k][0], origin=rows[k][1]) for k in order])


def conflict(exe, root, out, result, *, policy):
    profile, sample, carrier, source, existing, outputs, rows = fixture(root, policy)
    before = stamps(existing)
    body, blank = comment_body(carrier)
    require(not blank and len(before) == len(existing), "Ambiguous fixture")
    with launch(exe, [sample, carrier], profile, out, result) as w:
        verify_private(w, exe, profile)
        title, phase = extract(w, sample, carrier, source, policy)
        first = visible(w, rows)
        require(0 < len(first) < COUNT and len(set(first)) == len(first), "Expected hidden rows")
        w.shot("02-top")
        verify_private(w, exe, profile)
        w.button(COPY, Access.BUTTON)
        w.wait_for("已复制任务详情")
        order = walk(w, rows, first)
        w.key(wc.VK_ESCAPE)
        w.absent(COPY)
        w.button(carrier.name, Access.TAB)
        review(w)
        verify_private(w, exe, profile)
        menu(w, "注释")
        choose(w, "粘贴", "注释")
        w.shot("04-pasted")
        w.button("保存", Access.BUTTON)
        until(lambda: bool(comment_body(carrier)[1]), "The private text did not reach the comment")
        w.wait_for(DOCUMENT, Access.ENTRY)
    after, raw = comment_body(carrier)
    require(after == body and stamps(existing) == before, "Original archive or existing file changed")
    same_archive(sample, source)
    same_archive(carrier, CARRIER)
    folder = root/"docs"
    require(set(root.iterdir()) == {sample, carrier, profile, folder, root/SAVED}
            and set(folder.iterdir()) == {p for p in (*existing, *outputs) if p.parent == folder}
            and all(p.read_bytes() == data for p, data in outputs.items()), "Unexpected outputs")
    header = [title, "状态    " + phase, "路径    " + str(sample), "结果    " + str(root),
              f"文件    {len(outputs)}", f"跳过    {COUNT if policy == 'skip' else 0}",
              f"自动改名    {COUNT if policy == 'rename' else 0}", "原包    已保留"]
    result.update(policy=policy, originals=before, outputs=stamps(outputs), visible_at_copy=first,
                  checked_offscreen=COUNT-len(first), **inspect_copy(raw, header, rows, order))


CASES = {p: partial(conflict, policy=p) for p in POLICIES}

if __name__ == "__main__":
    raise SystemExit(main(CASES))
