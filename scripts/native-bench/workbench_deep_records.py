"""Deep continuation and read-only records on a private native desktop.

Use generated ZIP/TXT data in the existing isolated worktree fixture only. No
clipboard, shell reveal, external viewer or recycling action is invoked.
"""
import win32con as wc

from creation_controls import seed
from workbench import Access, hosted_scratch, ROOT, archive, cached_observation, launch, main, require, same_archive, until
from workbench_deep_session import reach
from workbench_focus import focus
from workbench_many_results import detail, put, stamps, tall


OPEN = "查看输出与保留明细"
TITLE = "输出与保留明细"
BACK = "返回任务"
CONTINUE = "继续或重新保存"
SKIP = "跳过选中项"
END = "结束会话"
ACTIVE = "继续深度解压"
LOCATION = "查看恢复目录"
LIMIT = "已达到最大解压层数"
INNER = ["left.zip", "middle.zip", "right.zip"]


@cached_observation
def opener(w):
    ax = w.ax
    w.app.check(w.hwnd)
    nodes = ax.root.FindAllBuildCache(ax.api.TreeScope_Children, ax.filter, ax.query)
    matches = []
    for index in range(nodes.Length):
        node = nodes.GetElement(index)
        if (node.CachedProcessId == w.app.pid and node.CachedControlType == Access.BUTTON
                and node.CachedName == OPEN):
            matches.append(node)
    require(len(matches) == 1, "Missing or ambiguous records button")
    return matches[0]


def entries(w):
    return [i.name for i in w.ax.snapshot() if i.role == Access.ENTRY]


def pending(w, sample, names):
    w.wait_for(ACTIVE)
    w.wait_for(CONTINUE, Access.BUTTON)
    w.wait_for(OPEN, Access.BUTTON)
    until(lambda: sorted(entries(w)) == sorted(names), "Pending names differ")
    order = entries(w)
    require(sorted(order) == sorted(names), "Unstable pending table")
    selected = order[1]
    w.button(selected, Access.ENTRY)
    expected = f"{selected}\n{LIMIT}\n{sample} → {selected}"
    require(detail(w, selected, sample) == expected, "Wrong pending node or reason")
    return selected, expected


def read_records(w, sample, names, *, escape):
    selected, before = pending(w, sample, names)
    node = opener(w)
    w.app.check(w.hwnd)
    node.SetFocus()
    w.record["actions"].append(["SetFocus", OPEN])
    until(lambda: focus(w) == [OPEN], "Records button did not acquire keyboard focus")
    w.shot("01-before" if escape else "04-after-skip")
    w.key(wc.VK_SPACE)
    w.wait_for(TITLE)
    w.wait_for(BACK, Access.BUTTON)
    for action in (SKIP, CONTINUE, END, LOCATION, "复制任务详情"):
        w.absent(action)
    require(not any(i.role == Access.EDIT for i in w.ax.snapshot()), "Editable read-only detail")
    expected = {"保留内包    " + sample.name + " → " + name: f"{sample} → {name}" for name in INNER}
    w.wait_for(f"记录  {len(INNER)} 项")
    until(lambda: sorted(entries(w)) == sorted(expected), "Read-only records lost an inner ZIP")
    # Finish on another item even if the pending subset ends with this ZIP.
    rows = sorted(entries(w), key=lambda s: not s.endswith(" → " + selected))
    require(len(set(rows)) == len(INNER), "Duplicate records")
    for label in rows:
        w.button(label, Access.ENTRY)
        require(detail(w, label, sample) == label + "\n" + expected[label],
                "Retained item lost its complete ancestry")
    require(not rows[-1].endswith(" → " + selected), "Detail selection did not move")
    w.shot("02-records" if escape else "05-retained")
    if escape:
        w.key(wc.VK_ESCAPE)
    else:
        w.button(BACK, Access.BUTTON)
    w.wait_for(ACTIVE)
    until(lambda: focus(w) == [OPEN], "Returning did not restore the records button")
    require(sorted(entries(w)) == sorted(names) and detail(w, selected, sample) == before,
            "Read-only selection replaced the pending action target")
    w.shot("03-return" if escape else "06-return")
    return selected


def historical_summary(w):
    w.wait_for("此任务已续接。以下为当时的记录，最新结果请查看后续任务。")
    invalid = ("等待重试或保留", "排查后重新保存", "提高压缩包数后可继续检查", "待完整性检查后决定")
    require(not any(s in item.name for item in w.ax.snapshot() for s in invalid),
            "Superseded history still offers a live action")


def historical_rows(w, sample, pending_suffixes, retained, reason=LIMIT):
    pending = {"当时待处理    " + sample.name + suffix: str(sample) + suffix
               for suffix in pending_suffixes}
    require(len(pending) == len(pending_suffixes), "Test expects distinct ancestor chains")
    w.wait_for(f"当时待处理  {len(pending)} 项")
    until(lambda: sorted(entries(w)) == sorted([*pending, *retained]),
          "Historical snapshot lost its pending reasons or retained files")
    for label, source in pending.items():
        reach(w, label, Access.ENTRY)
        w.wait_for(f"{label}\n当时的原因    {reason}\n{source}")
    for action in (LOCATION, CONTINUE, END, SKIP, OPEN, "返回待处理会话"):
        w.absent(action)
    require(not any(i.role == Access.EDIT for i in w.ax.snapshot()), "History became editable")


def historical(w, sample, names, label, stage, shot):
    until(lambda: sum(i.name.startswith(label + "  ·  已续接  ·  ") for i in w.ax.snapshot()) == 1,
          "Missing superseded job")
    w.button("详情  ·  " + label, Access.BUTTON)
    w.wait_for("当时的恢复目录  " + str(stage))
    historical_summary(w)
    for name in (LOCATION, CONTINUE, END, SKIP, OPEN):
        w.absent(name)
    retained = ["保留内包    " + sample.name + " → " + name for name in INNER]
    historical_rows(w, sample, [" → " + name for name in names], retained)
    w.shot(shot)
    w.key(wc.VK_ESCAPE)
    w.absent("当时的恢复目录  " + str(stage))


def records(exe, root, out, result):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve() == root and root.is_relative_to((ROOT/"evidence").resolve())
            and not any(root.iterdir()), "Use a new private worktree evidence directory")
    sample, stage_base, profile = root/"continuation-archive.zip", root/"staged", root/"profile"
    stage_base.mkdir()
    seed(profile, sameFolder=True, deepExtract=True, overwrite="rename", reduceMotion=True,
         openAfter=False, closeAfter=False,
         deepLimits=dict(depth=1, recovery_directory=str(stage_base)))
    contents = {"outer.txt": b"Read only stored payload"}
    for name in INNER:
        contents[name] = archive({"report.txt": ("Nested contents: " + name).encode()})
    put(sample, archive(contents))
    original = stamps([sample])
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for("outer.txt", Access.ENTRY)
        tall(w, 1100)
        w.button("深度解压", Access.BUTTON)
        w.wait_for(ACTIVE)
        stages = list(stage_base.glob("deep-*"))
        require(len(stages) == 1 and stages[0].is_dir(), "Wrong recovery directory")
        stage = stages[0]
        skip = read_records(w, sample, INNER, escape=True)
        reach(w, SKIP, Access.BUTTON)
        label = "继续解压  ·  " + sample.name
        w.wait_for(label)
        remaining = [s for s in INNER if s != skip]
        chosen = read_records(w, sample, remaining, escape=False)
        w.key(wc.VK_ESCAPE)
        w.absent(ACTIVE)
        w.button("任务", Access.BUTTON)
        historical(w, sample, INNER, "深度解压  ·  " + sample.name, stage, "07-history")
        w.button("详情  ·  " + label, Access.BUTTON)
        w.wait_for(ACTIVE)
        require(sorted(entries(w)) == sorted(remaining), "Reopening selected another job")
        reach(w, END, Access.BUTTON)
        w.wait_for("保留原压缩包和恢复目录。会话结束后无法再从此节点继续。")
        w.button(END, Access.BUTTON)
        w.wait_for("会话已结束；原压缩包和恢复目录已保留。")
        w.absent("此任务已续接。以下为当时的记录，最新结果请查看后续任务。")
        w.wait_for("恢复目录  " + str(stage))
        w.wait_for(LOCATION, Access.BUTTON)
        w.absent(CONTINUE)
        w.absent(SKIP)
        w.shot("08-final")
        w.key(wc.VK_ESCAPE)
        historical(w, sample, remaining, label, stage, "09-resumed-history")
    require(stamps([sample]) == original and set(root.iterdir()) == {stage_base, profile, sample},
            "Changed source or unexpectedly published a destination")
    same_archive(sample, contents)
    for name, data in contents.items():
        require(any(p.read_bytes() == data for p in stage.rglob(name)),
                f"Missing verified recovery payload for {name}")
    result.update(source=original, skipped=skip, remaining=remaining, selected_after_resume=chosen,
                  returned_focus=[OPEN, OPEN], retained=list(contents), historical=2,
                  final_location_advertised=True, location_invoked=False)


if __name__ == "__main__":
    raise SystemExit(main({"records": records}))
