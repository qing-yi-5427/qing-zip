"""A late second archive must not supersede an explicit tab, row or checkbox choice.

Only generated, read-only ZIPs are opened on an isolated desktop. Record the
actual window title, UIA identities and file hashes, independently of paint.
"""
from functools import partial
import time
import zipfile

from browser import hashes, title, zip_file
from workbench import Access, launch, main, require, until
from workbench_list_focus import inspect_selection
from workbench_windows import forward

CHECKBOX = 50002


def large(path, size):
    with zipfile.ZipFile(path, "x", allowZip64=True) as z:
        for i in range(size):
            z.writestr(f"data-{i:05}.txt", b"ordinary record")
    return path


def exercise(action, exe, root, out, result):
    items = {"keep.txt": b"selected"}
    if action == "checkbox":
        items["other.txt"] = b"unselected control"
    first = zip_file(root, "continuation-archive.zip", items)
    final = zip_file(root, "final.zip", {"late.txt": b"last"})
    large_a = large(root / "分析数据-A.zip", 76000)
    large_b = root / "分析数据-B.zip"
    with large_b.open("xb") as target:
        target.write(large_a.read_bytes())
    files = [first, large_a, large_b, final]
    before = hashes(files)
    with launch(exe, files, root / "profile", out, result) as w:
        name, role = (first.name, Access.TAB) if action == "tab" else ("keep.txt", Access.ENTRY)
        if action == "checkbox":
            # UIA Invoke takes a different route. Hit the real checkbox through
            # the isolated HWND before the remaining archives can arrive.
            name, role = "选择 keep.txt", CHECKBOX
        if action != "auto":
            x, y = w.ax.point(name, role)
            items_before = w.ax.snapshot()
            early = [item.name for item in items_before if item.role == Access.TAB]
            if action == "checkbox":
                require(first.name in early and
                        {i.name for i in items_before if i.role == Access.ENTRY} == set(items),
                        "Missed the initial archive's checkbox")
                result["checkbox_point"] = [x, y]
            result["before"] = early
            require(final.name not in early, "Missed input window, final ZIP was already open")
            w.input.click(x, y)
            w.record["actions"].append([name, x, y])
        until(lambda: sum(i.role == Access.TAB for i in w.ax.snapshot()) == len(files),
              "Not all four files have opened", 40)
        time.sleep(.4)
        after = sorted(item.name for item in w.ax.snapshot() if item.role == Access.TAB)
        require(after == sorted(before), f"Lost tab names: {after}")
        w.shot("01-after")
        wanted = final if action == "auto" else first
        title(w, wanted.name)
        w.wait_for("late.txt" if action == "auto" else "keep.txt", Access.ENTRY)
        if action == "checkbox":
            selected = inspect_selection(w, items)
            result["after_arrival"] = selected
            require(selected == {"keep.txt": True, "other.txt": False},
                    "The checkbox choice did not survive the background listings")
            require(w.wait_for("keep.txt", Access.ENTRY).focus,
                    "Deferred listing stole keyboard focus from the selected row")
        if action in ("row", "checkbox"):
            w.wait_for("选中项的更多操作", Access.BUTTON)
        result["active"] = wanted.name
        w.button("任务", Access.BUTTON)
        w.wait_for(first.name, Access.BUTTON)
        w.shot("02-opened")
        # A later second-instance handoff to an already open archive is a
        # separate request and should still activate its own destination.
        peer = first if action == "auto" else final
        forward(w, root, [peer.name])
        title(w, peer.name)
        w.wait_for("keep.txt" if action == "auto" else "late.txt", Access.ENTRY)
        w.shot("03-later")
        result["forwarded"] = peer.name
    require(hashes(files) == before, "One of the four inputs changed")
    result["originals"] = before


if __name__ == "__main__":
    raise SystemExit(main({case: partial(exercise, case) for case in ("auto", "tab", "row", "checkbox")}))
