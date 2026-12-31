"""Reopen one of two same-name ordinary ZIPs after replacement or relocation.

Only the first disposable input is changed, either rewritten or renamed.
No shell invocation, context menu, live clipboard or repair action.
"""
from functools import partial

import win32con as wc

from host import digest
from workbench import Access, archive, launch, main, require, same_archive, until
from workbench_intake_limits import history, inputs, tabs, write


def exercise(exe, root, out, result, *, missing=False):
    folder = inputs(exe, root)
    profile = folder.parent
    original = archive({"first.txt": b"old input"})
    other = {"second.txt": b"untouched"}
    left = folder / "alpha" / "daily.zip"
    right = folder / "beta" / "daily.zip"
    left.parent.mkdir()
    right.parent.mkdir()
    write(left, original)
    write(right, archive(other))
    peer = digest(right)
    for i, (path, name) in enumerate(((left, "first.txt"), (right, "second.txt")), 1):
        with launch(exe, [path], profile, out, result) as w:
            w.wait_for(name, Access.ENTRY)
            w.shot(f"0{i}-initial")
    history(profile, [right, left])

    changed = b"A plain note is not a ZIP archive.\n"
    require(left.resolve(strict=True) == left and left.read_bytes() == original,
            "Fixture changed before replacement")
    moved = left.with_name("relocated.zip")
    if missing:
        left.rename(moved)
    else:
        with left.open("r+b") as f:
            f.write(changed)
            f.truncate()
    failed, valid = (f"{p.name}  ·  {p.parent}" for p in (left, right))
    with launch(exe, [], profile, out, result) as w:
        w.button("最近打开", Access.BUTTON)
        w.wait_for(valid, Access.BUTTON)
        w.button(failed, Access.BUTTON)
        w.wait_for("关闭对话框", Access.BUTTON)
        if missing:
            w.wait_for("无法开始操作")
            until(lambda: any(left.name in row.name and "来源不存在或已移动。" in row.name
                              for row in w.ax.snapshot()), "Missing path not reported")
        else:
            until(lambda: any(row.name.startswith("状态  失败") for row in w.ax.snapshot()),
                  "A changed recent item did not signal its failure")
        w.shot("03-changed")
        w.key(wc.VK_ESCAPE)
        w.absent("关闭对话框")
        tabs(w, [])
        w.absent("first.txt")
        w.button("最近打开", Access.BUTTON)
        w.wait_for(valid, Access.BUTTON)
        if missing:
            w.button("从记录中移除  ·  " + failed, Access.BUTTON)
            w.wait_for(right.name, Access.BUTTON)
            w.absent(failed)
            w.shot("04-removed")
        else:
            w.button(valid, Access.BUTTON)
            w.wait_for("second.txt", Access.ENTRY)
            w.absent("first.txt")
            tabs(w, [right])
            w.shot("04-peer")
    if missing:
        history(profile, [right])
        with launch(exe, [], profile, out, result) as w:
            w.button(right.name, Access.BUTTON)
            w.wait_for("second.txt", Access.ENTRY)
            w.absent("first.txt")
            tabs(w, [right])
            w.shot("05-after-restart")
        history(profile, [right])
        require(digest(right) == peer and moved.read_bytes() == original
                and set(folder.rglob("*.zip")) == {moved, right}, "Moved or surviving file changed")
        same_archive(right, other)
        result.update(moved=digest(moved), untouched_peer=peer, no_stale_tab=True,
                      removal_persisted=True)
        return
    history(profile, [right, left])
    require(digest(right) == peer and left.read_bytes() == changed
            and set(folder.rglob("*.zip")) == {left, right}, "Input files changed")
    same_archive(right, other)
    result.update(failed_input=digest(left), untouched_peer=peer, no_stale_tab=True)


if __name__ == "__main__":
    raise SystemExit(main({"changed": exercise, "missing": partial(exercise, missing=True)}))
