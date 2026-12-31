"""D01 and D03 on a private native desktop with generated ZIP and TXT inputs.

The batch checks the final dedicated directory against the draft and an
existing namesake. The single-job case deliberately gives two pending nodes
identical display names, then verifies which payload was actually decoded.
"""
from hashlib import sha256
import re

import win32con as wc

from creation_controls import seed
from workbench import Access, ROOT, archive, hosted_scratch, launch, main, require, same_archive, same_tree, until
from workbench_batch import batch
from workbench_deep_records import (ACTIVE, CONTINUE, END, LIMIT, LOCATION, OPEN, SKIP,
                                    entries, historical_rows, historical_summary)
from workbench_deep_session import adjust, reach
from workbench_many_results import put, stamps, tall


LEAF = "page.zip"
PARENTS = ("east.zip", "west.zip")


def fresh(exe, root, depth, **limits):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve(strict=True) == root and root.is_relative_to((ROOT / "evidence").resolve())
            and str(root).isascii() and not any(root.iterdir()), "Expected an empty G: worktree evidence TEMP or hosted scratch fixture")
    require(exe.is_relative_to(ROOT) and exe.name == "qing-zip.exe"
            and b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Expected a local native test build")
    profile, recovery = root / "profile", root / "staged"
    recovery.mkdir()
    seed(profile, sameFolder=True, deepExtract=True, overwrite="rename", reduceMotion=True,
         closeAfter=False, openAfter=False, remember=False,
         deepLimits=dict(depth=depth, recovery_directory=str(recovery), **limits))
    return profile, recovery


def private(w, exe, profile):
    w.app.check(w.hwnd)
    require(w.app.exe == exe and w.app.pid == w.record["pid"] and w.app.profile == profile
            and re.fullmatch("QzBench[0-9a-f]{32}", w.record["desktop"])
            and not w.record["webview_instrumented"]
            and (profile / ".qing-bench").read_bytes() == b"isolated-v1",
            "The window is not in the expected private profile and desktop")


def extensionless(exe, root, out, result):
    profile, recovery = fresh(exe, root, 4)
    folder = root / "inputs"
    folder.mkdir()
    source, extra = folder / "bundle.zip", folder / "other.zip"
    taken, target = folder / "bundle", folder / "bundle (2)"
    taken.mkdir()
    sentinel = taken / "report.txt"
    payload = b"Decoded from a ZIP without an extension.\n"
    # A sole archive wrapper should disappear. Only its actual file is published.
    members = {"payload": archive({"report.txt": payload})}
    put(source, archive(members))
    put(extra, archive({"other.txt": b"Removed from the draft"}))
    put(sentinel, b"Existing, unrelated report.\n")
    before = stamps([source, extra, sentinel])
    originals = {p.relative_to(folder).as_posix(): p.read_bytes() for p in (source, extra, sentinel)}
    with launch(exe, [], profile, out, result) as w:
        private(w, exe, profile)
        with batch(w) as b:
            private(b, exe, profile)
            b.button("深度解压", Access.TAB)
            b.add(source)
            b.add(source)
            b.wait_for("这些路径已在列表中。", Access.STATUS)
            require(len(b.rows()) == 1, "Repeated source was not deduplicated")
            b.add(extra)
            require(len(b.rows()) == 2, "The second archive was not admitted")
            b.key(wc.VK_DELETE)
            until(lambda: len(b.rows()) == 1, "Removal did not leave one source")
            draft, = b.rows()
            require(draft.splitlines()[0].strip() == str(source)
                    and "预计  →  bundle" in draft.splitlines()
                    and draft.splitlines()[-1] == str(folder), f"Incorrect projection: {draft}")
            same_tree(folder, originals)
            b.shot("01-draft")
            b.button("开始解压", Access.BUTTON)
            b.wait_for("新批次", Access.BUTTON)
            heading = "已完成    2 个压缩包  ·  已保存 1 个文件  ·  2 层"
            until(lambda: any(n.name.startswith(heading) for n in b.ax.snapshot()),
                  "Expected two decoded layers and one published file")
            rows = [r.splitlines()[0] for r in b.rows()]
            require(rows == [f"输出目录  {target}"], f"Unexpected receipt: {rows}")
            b.shot("02-numbered")
    same_archive(source, members)
    same_tree(folder, {**originals, "bundle (2)/report.txt": payload})
    require(stamps([source, extra, sentinel]) == before, "Changed a source or the existing report")
    require(set(folder.iterdir()) == {source, extra, taken, target}
            and set(root.iterdir()) == {profile, recovery, folder}, "Unexpected output directory")
    result.update(originals=before, projected=draft, output=rows[0], checked_depth=2,
                  payload_sha256=sha256(payload).hexdigest(), duplicate_ignored=True, removed=True)


def selected_parent(w, sample, allowed):
    expected = {f"{LEAF}\n{LIMIT}\n{sample} → {parent} → {LEAF}": parent for parent in allowed}
    observed = []

    def selected():
        items = w.ax.snapshot()
        bodies = [i.name for i in items if i.role != Access.ENTRY and i.name.startswith(LEAF + "\n")]
        if len(bodies) == 1 and bodies[0] in expected:
            observed[:] = [expected[bodies[0]]]
            return True

    until(selected, "The selected row did not expose the expected full parent chain")
    return observed[0]


def select_second(w, sample):
    until(lambda: entries(w) == [LEAF, LEAF], "Expected two identically named pending nodes")
    first = selected_parent(w, sample, PARENTS)
    # Access.point deliberately rejects duplicate captions. Pick the lower
    # of exactly two whole, non-overlapping rows in this verified client.
    rows = sorted((i.rect for i in w.ax.snapshot() if i.role == Access.ENTRY and i.name == LEAF),
                  key=lambda rect: rect[1])
    _, _, width, height = w.app.info(w.hwnd)["client"]
    require(len(rows) == 2 and rows[0][3] <= rows[1][1]
            and all(0 <= l < r <= width and 0 <= t < b <= height for l, t, r, b in rows),
            f"Clipped or overlapping pending rows: {rows}")
    left, top, right, bottom = rows[1]
    x, y = (left + right) / (2 * w.input.scale), (top + bottom) / (2 * w.input.scale)
    w.input.click(x, y)
    w.record["actions"].append(["second " + LEAF, x, y])
    second = selected_parent(w, sample, set(PARENTS) - {first})
    return first, second


def historical(w, label, stage, expected, shot, sample, suffixes, reason=LIMIT):
    until(lambda: sum(i.name.startswith(label + "  ·  已续接  ·  ") for i in w.ax.snapshot()) == 1,
          "Missing superseded task " + label)
    w.button("详情  ·  " + label, Access.BUTTON)
    w.wait_for("当时的恢复目录  " + str(stage))
    historical_summary(w)
    for name in (ACTIVE, CONTINUE, SKIP, END, LOCATION, OPEN, "返回待处理会话"):
        w.absent(name)
    historical_rows(w, sample, suffixes, expected, reason)
    w.shot(shot)
    w.key(wc.VK_ESCAPE)
    w.absent("当时的恢复目录  " + str(stage))


def same_leaf(exe, root, out, result):
    profile, recovery = fresh(exe, root, 2)
    sample = root / "atlas.zip"
    payloads = {name: ("Report from " + name).encode("ascii") for name in PARENTS}
    leaves = {name: archive({"report.txt": data}) for name, data in payloads.items()}
    contents = {name: archive({LEAF: data}) for name, data in leaves.items()}
    put(sample, archive(contents))
    before = stamps([sample])
    with launch(exe, [sample], profile, out, result) as w:
        private(w, exe, profile)
        for name in PARENTS:
            w.wait_for(name, Access.ENTRY)
        tall(w, 1100)
        w.button("深度解压", Access.BUTTON)
        w.wait_for(ACTIVE)
        w.wait_for(CONTINUE, Access.BUTTON)
        stages = list(recovery.glob("deep-*"))
        require(len(stages) == 1 and stages[0].is_dir(), "Expected one private recovery folder")
        stage = stages[0]
        require(not list(stage.rglob("report.txt")), "Depth three was decoded before approval")
        w.shot("01-identical-names")
        first, second = select_second(w, sample)
        result.update(initial_parent=first, selected_parent=second, leaf=LEAF)
        w.shot("02-second-selected")
        adjust(w, 3)  # Records 03-limits and submits only the selected pending node.
        resumed = "继续解压  ·  " + sample.name
        w.wait_for(resumed)
        w.wait_for("待处理  " + LEAF)
        w.wait_for(f"{LIMIT}\n{sample} → {first} → {LEAF}")
        require([p.read_bytes() for p in stage.rglob("report.txt")] == [payloads[second]],
                "Decoded the wrong sibling or both siblings")
        w.shot("04-first-still-pending")
        reach(w, END, Access.BUTTON)
        w.wait_for("保留原压缩包和恢复目录。会话结束后无法再从此节点继续。")
        w.button(END, Access.BUTTON)
        w.wait_for("会话已结束；原压缩包和恢复目录已保留。")
        w.wait_for("恢复目录  " + str(stage))
        w.wait_for(LOCATION, Access.BUTTON)
        for name in (ACTIVE, CONTINUE, SKIP, END, "返回待处理会话"):
            w.absent(name)
        w.shot("05-ended")
        w.key(wc.VK_ESCAPE)
        w.button("任务", Access.BUTTON)

        def retained(parent):
            prefix = f"保留内包    {sample.name} → {parent}"
            return [prefix, prefix + " → " + LEAF]

        def pending(parent):
            return f" → {parent} → {LEAF}"

        historical(w, "深度解压  ·  " + sample.name, stage, retained(first) + retained(second),
                   "06-initial-history", sample, [pending(first), pending(second)])
        historical(w, resumed, stage, retained(first), "07-resumed-history", sample, [pending(first)])
    require(stamps([sample]) == before and set(root.iterdir()) == {sample, profile, recovery},
            "The original was changed or an incomplete result was published")
    same_archive(sample, contents)
    require(list(recovery.glob("deep-*")) == [stage]
            and [p.read_bytes() for p in stage.rglob("report.txt")] == [payloads[second]]
            and any(p.read_bytes() == leaves[first] for p in stage.rglob(LEAF)),
            "Session end or history inspection lost or reused a staged member")
    result.update(original=before, remaining_parent=first, historical_receipts=2, published=False,
                  decoded_sha256=sha256(payloads[second]).hexdigest(),
                  retained_sha256=sha256(leaves[first]).hexdigest())


def root_skip(exe, root, out, result):
    # An arrow in the real file name is ordinary text, not an ancestry separator.
    profile, recovery = fresh(exe, root, 8, files=1)
    sample = root/"first → second.zip"
    contents = {"a.txt": b"first", "b.txt": b"second"}
    put(sample, archive(contents))
    before = stamps([sample])
    with launch(exe, [sample], profile, out, result) as w:
        private(w, exe, profile)
        tall(w, 1100)
        w.wait_for("a.txt", Access.ENTRY)
        w.button("深度解压", Access.BUTTON)
        w.wait_for(ACTIVE)
        w.wait_for("待处理  " + sample.name)
        w.wait_for("已达到累计解码文件数量限制\n" + str(sample))
        w.wait_for(CONTINUE, Access.BUTTON)
        stages = list(recovery.glob("deep-*"))
        require(len(stages) == 1 and stages[0].is_dir(), "Missing initial recovery folder")
        w.shot("01-initial-limit")
        reach(w, SKIP, Access.BUTTON)
        w.wait_for("深度解压已结束，已保存 0 个文件。跳过的初始压缩包已保留。")
        w.wait_for("文件  0")
        w.wait_for("最大深度  1")
        w.wait_for("原包  已保留")
        w.wait_for("保留原包    " + sample.name, Access.ENTRY)
        require(not any("内包" in i.name or "内层压缩包" in i.name for i in w.ax.snapshot()),
                "A skipped root was reported as an inner archive")
        for name in (ACTIVE, CONTINUE, SKIP, END, LOCATION, OPEN, "打开结果位置"):
            w.absent(name)
        w.shot("02-root-retained")
        w.key(wc.VK_ESCAPE)
        w.button("任务", Access.BUTTON)
        historical(w, "深度解压  ·  " + sample.name, stages[0], [], "03-old-attempt",
                   sample, [""], "已达到累计解码文件数量限制")
    require(stamps([sample]) == before and set(root.iterdir()) == {sample, profile, recovery},
            "Skipping a root changed an original or created output")
    same_archive(sample, contents)
    result.update(original=before, initial_retained=True, published=False, historical_receipts=1)


if __name__ == "__main__":
    raise SystemExit(main({"extensionless": extensionless, "same_leaf": same_leaf,
                           "root_skip": root_skip}))
