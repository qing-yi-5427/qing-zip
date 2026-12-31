"""N01. Open an inner ZIP against an explicitly refreshed parent.

Only the two newly created ordinary ZIPs may be renamed, each to a free
name. The second version is present before any refresh. Only the private
HWND receives input. No editor, overwrite, writeback, delete, Shell
action, context menu or real user data is involved.
"""
import hashlib

import win32con as wc
from workbench import Access, ROOT, archive, hosted_scratch, launch, main, require, same_archive, until

OUTER = "outer.zip"
CHILD = "inner.zip"
OLD = "old.txt"
NEW = "new.txt"
SENTINEL_A = "edition-a.txt"
SENTINEL_B = "edition-b.txt"


def make(root, name, sentinel, title, text):
    child = archive({title: text})
    contents = {CHILD: child, sentinel: b"parent marker"}
    file = root / name
    with file.open("xb") as out:
        out.write(archive(contents))
    same_archive(file, contents)
    return file, child


def signature(file):
    st = file.stat()
    return [st.st_dev, st.st_ino, st.st_mtime_ns, st.st_size,
            hashlib.sha256(file.read_bytes()).hexdigest()]


def rename_own(root, source, target, expected):
    require(source.parent == target.parent == root
            and source.resolve(strict=True) == source
            and target.resolve() == target and not target.exists()
            and (source.name, target.name) in {(OUTER, "held.zip"), ("second.zip", OUTER)}
            and signature(source) == expected, "Unexpected private fixture or target")
    # Windows rename refuses an occupied destination.
    source.rename(target)
    require(not source.exists() and signature(target) == expected, "Unexpected renamed bytes")


def tabs(w, *expected):
    def current():
        names = [i.name for i in w.ax.snapshot() if i.role == Access.TAB]
        return sorted(names) == sorted(expected)
    until(current, "Unexpected tab identities or duplicate nested tab")
    w.record["actions"].append(["tabs", *expected])


def open_child(w, title):
    w.button(CHILD, Access.ENTRY)
    w.submit()
    w.wait_for(title, Access.ENTRY)
    tabs(w, OUTER, CHILD)


def refresh(w, marker):
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("刷新", Access.MENU)
    # Successful listings leave the task list. The visible selection is
    # replaced by a fresh listing, even for a refresh of identical bytes.
    w.wait_for("解压到", Access.BUTTON)
    w.wait_for(marker, Access.ENTRY)
    w.wait_for(CHILD, Access.ENTRY)


def export_old(w, root, child):
    target = root / CHILD
    require(not target.exists(), "Expected a new export path")
    w.wait_for(OLD, Access.ENTRY)
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("另存为…", Access.MENU)
    require(w.wait_for("保存位置", Access.EDIT).focus, "Missing inner-copy folder field")
    w.input.text(str(root))
    w.button("保存副本", Access.BUTTON)
    until(target.is_file, "Old independent copy could not be saved")
    w.absent("保存副本")
    require(target.read_bytes() == child, "Exported another version of the inner ZIP")
    same_archive(target, {OLD: b"previous inner version"})
    return signature(target)[-1]


def reopened(w):
    entries = w.ax.snapshot()
    if any(i.role == Access.ENTRY and i.name == OLD for i in entries):
        return "prior_version"
    if any(i.role == Access.ENTRY and i.name == NEW for i in entries):
        return "replaced_the_open_tab"
    # This requires an explicit, actionable user-facing decision. A failed
    # read, a timeout, a retained stale tab or no visible response cannot pass.
    if any(("变化" in i.name or "已更改" in i.name or "版本不同" in i.name)
           and ("另存" in i.name or "关闭" in i.name) for i in entries):
        return "refused"
    return None


def exercise(exe, root, out, result, *, change):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve() == root and root.is_relative_to((ROOT / "evidence").resolve())
            and str(root).isascii() and not any(root.iterdir()),
            "Use an empty, independent ASCII G: worktree evidence TEMP")
    path, child = make(root, OUTER, SENTINEL_A, OLD, b"previous inner version")
    held = root / "held.zip"
    before = signature(path)
    expected = {OUTER: before}
    if change:
        second, incoming = make(root, "second.zip", SENTINEL_B, NEW, b"current inner version")
        newer = signature(second)
        require(before[1] != newer[1] and before[-1] != newer[-1] and child != incoming,
                "Independent versions required")
    result["original"] = before
    result["expected"] = expected
    try:
        with launch(exe, [path], root / "profile", out, result) as w:
            w.wait_for(SENTINEL_A, Access.ENTRY)
            w.wait_for(CHILD, Access.ENTRY)
            open_child(w, OLD)
            w.shot("01-first-open")
            w.button(OUTER, Access.TAB)
            w.wait_for(SENTINEL_A, Access.ENTRY)
            w.button(SENTINEL_A, Access.ENTRY)
            w.wait_for("解压选中", Access.BUTTON)
            if change:
                rename_own(root, path, held, before)
                rename_own(root, second, path, newer)
                expected[held.name] = before
                expected[OUTER] = newer
            refresh(w, SENTINEL_B if change else SENTINEL_A)
            if change:
                w.absent(SENTINEL_A)
            tabs(w, OUTER, CHILD)
            w.shot("02-refreshed")
            w.button(CHILD, Access.ENTRY)
            w.submit()
            observed = []

            def settled():
                state = reopened(w)
                if state:
                    observed.append(state)
                return bool(state)

            until(settled, "No unambiguous nested-open decision")
            decision = result["decision"] = observed[-1]
            w.shot("03-reopen-decision")
            if change and decision == "refused":
                w.key(wc.VK_ESCAPE)
                w.wait_for(SENTINEL_B, Access.ENTRY)
                tabs(w, OUTER, CHILD)
                w.button(CHILD, Access.TAB)
            # Preserve independent export evidence even in the red run.
            result["old_export_sha256"] = export_old(w, root, child)
            tabs(w, OUTER, CHILD)
            w.shot("04-old-copy")
            w.button("关闭标签  ·  inner.zip  Ctrl+W", Access.BUTTON)
            tabs(w, OUTER)
            open_child(w, NEW if change else OLD)
            if change:
                w.absent(OLD)
            w.shot("05-clean-reopen")
            result["after_old_close"] = NEW if change else OLD
    finally:
        result["after"] = {name: signature(root / name) for name in expected}
        require(expected == result["after"], "A generated parent changed")
    if change:
        same_archive(path, {CHILD: incoming, SENTINEL_B: b"parent marker"})
        same_archive(held, {CHILD: child, SENTINEL_A: b"parent marker"})
    require(result["decision"] == ("refused" if change else "prior_version"),
            "Refreshed parent silently selected an obsolete or different inner copy")
    if not change:
        result["decision"] = "unchanged_reused"


def unchanged(exe, root, out, result):
    exercise(exe, root, out, result, change=False)


def changed(exe, root, out, result):
    exercise(exe, root, out, result, change=True)


if __name__ == "__main__":
    raise SystemExit(main({"unchanged": unchanged, "changed": changed}))
