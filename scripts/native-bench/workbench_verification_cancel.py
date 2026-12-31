"""E04. Cancel the second selected ZIP extract with its tab still open.

The read-sharing observation is evidence of handle lifetime only. It does
not identify an engine, prove a cache hit, or replace integrity tests.
Use the same private workbench, isolated evidence TEMP and prepared debug/release
bundle as workbench_verification_tabs.py. No shell or clipboard actions.
"""
import win32con as wc

from creation_controls import seed
from workbench import Access, Window, launch, main, require, until
from workbench_verification_tabs import (
    FIRST, PREFIX, done, fixture, has_reader, identity, payload, select_and_submit,
)


def cancel_selected(exe, root, out, result):
    archive, side, count = fixture(root)
    before = {p.name: identity(p) for p in (archive, side)}
    output = root / "source"
    first, folder = output / "first.txt", output / "files"
    result.update(source=before, requested=count)
    require(not has_reader(root, archive, before[archive.name]), "Source held at baseline")
    profile = root / "profile"
    seed(profile, sameFolder=True, overwrite="error", deepExtract=False, openAfter=False,
         closeAfter=False, reduceMotion=True, status=True, theme="light")
    with launch(exe, [archive], profile, out, result) as w:
        w.wait_for(archive.name, Access.TAB)
        w.wait_for("first.txt", Access.ENTRY)
        w.wait_for("files/", Access.ENTRY)
        select_and_submit(w, "first.txt", "01-first")
        done(w)
        require(set(output.iterdir()) == {first} and first.read_bytes() == FIRST,
                "Initial selection expanded or failed")
        result["held_after_first"] = has_reader(root, archive, before[archive.name])
        require(result["held_after_first"], "No retained source read handle after initial selection")
        first_before = identity(first)
        select_and_submit(w, "files/", "02-folder")
        w.functional_delay = 0
        w.button("任务", Access.BUTTON)
        # There are two history entries with the same name. Only the
        # second is active. Check the whole activity row before the click.
        cancel = "取消  ·  智能解压  ·  source.zip"
        w.wait_for(cancel, Access.BUTTON)

        def publishing():
            if not folder.is_dir():
                return False
            visible = sum(1 for _ in folder.iterdir())
            if not 0 < visible < count:
                return False
            items = w.ax.snapshot()
            if (sum(i.name == cancel and i.role == Access.BUTTON for i in items) != 1
                    or not any(i.name.startswith(PREFIX) and "已用" in i.name for i in items)
                    or not any(i.name.startswith(PREFIX + "已完成  ·  ") for i in items)):
                return False
            result["visible_before_cancel"] = visible
            return True

        until(publishing, "Missed active publication of the selected folder", 80)
        w.button(cancel, Access.BUTTON)
        w.functional_delay = Window.functional_delay

        def terminal():
            return any(i.name.startswith(PREFIX + "已取消  ·  ")
                       or (i.name == "检查输出目录" and i.role == Access.BUTTON)
                       for i in w.ax.snapshot())

        until(terminal, "No cancellation outcome for the selected folder", 100)
        # Deliberately before closing any tab, switching pages, submitting a
        # different command or quitting. Those actions could release proof.
        until(lambda: not has_reader(root, archive, before[archive.name]),
              "The cancelled source still has a shared reader", 15)
        result["released_before_close"] = True
        survivors = sorted(folder.iterdir()) if folder.is_dir() else []
        require(len(survivors) < count, "Cancellation raced completion")
        result["retained"] = len(survivors)
        if survivors:
            w.wait_for("检查输出目录", Access.BUTTON)
            w.wait_for(f"已有 {len(survivors)} 项保留在 {output}。")
            require(not any(i.name == "重试" for i in w.ax.snapshot()), "Unsafe partial retry")
            w.shot("03-partial")
            w.key(wc.VK_ESCAPE)

        def history():
            names = [i.name for i in w.ax.snapshot()]
            return (sum(n.startswith(PREFIX + "已取消  ·  ") for n in names) == 1
                    and sum(n.startswith(PREFIX + "已完成  ·  ") for n in names) == 1
                    and cancel not in names)

        until(history, "Cancellation lost the earlier completed selection")
        w.shot("04-cancelled")
        w.key(wc.VK_ESCAPE)
        w.button(archive.name, Access.TAB)
        w.wait_for("files/", Access.ENTRY)
        require(not has_reader(root, archive, before[archive.name]),
                "Reader returned while the original tab was idle")
        w.shot("05-still-open")
    require(identity(first) == first_before and set(output.iterdir()) in ({first}, {first, folder}),
            "Prior output changed or selection expanded")
    require(not folder.exists() or folder.is_dir(), "Unexpected replacement of selected directory")
    after = sorted(folder.iterdir()) if folder.is_dir() else []
    require(after == survivors, "Window exit changed the retained file list")
    expected = {f"item-{i:05}.txt": i for i in range(count)}
    for p in after:
        require(p.name in expected and p.is_file() and p.read_bytes() == payload(expected[p.name]),
                "Unknown, incomplete or corrupt retained file")
    result["after"] = {p.name: identity(p) for p in (archive, side)}
    require(result["after"] == before and not (root / "side").exists(),
            "Synthetic source changed or unrelated output appeared")
    result.update(verified=1 + len(after), source_tab_open_after_cancel=True)


if __name__ == "__main__":
    raise SystemExit(main({"cancel_selected": cancel_selected}))
