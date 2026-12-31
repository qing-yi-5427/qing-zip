"""Verify that closing a focused archive tab retains tab-strip keyboard focus.

Only synthetic ZIPs, private profile and validated owned HWND. The one Delete
is sent to a proven middle tab with no selected member. There is no second
Delete, no Enter or confirmation, no global input and no shell integration.
"""
from __future__ import annotations

import win32con as wc
import win32gui

from browser import hashes, only, title, zip_file
from workbench import Access, launch, main, require, until
from workbench_focus import focus
from workbench_list_focus import inspect_selection


def observe(w, stem):
    w.shot(stem)
    w.app.check(w.hwnd)
    items = w.ax.snapshot()
    state = dict(title=win32gui.GetWindowText(w.hwnd),
                 tabs=[i.name for i in sorted(items, key=lambda i: i.rect[0])
                       if i.role == Access.TAB],
                 focused=[i.name for i in items if i.focus],
                 members=[i.name for i in items if i.role == Access.ENTRY])
    w.record.setdefault("steps", {})[stem] = state
    require(not any(i.name in ("确认删除", "删除包内条目") for i in items),
            "Tab command opened a member deletion dialog")
    return state


def scenario(*, selected=True, menu=False):
    def run(exe, root, out, result):
        a = zip_file(root, "alpha.zip", {"a.txt": b"A"})
        b = zip_file(root, "beta.zip", {"b.txt": b"B"})
        c = zip_file(root, "gamma.zip", {"c1.txt": b"C1", "c2.txt": b"C2"})
        paths = [a, b, c]
        before = hashes(paths)
        result.update(originals=before, selected=selected, menu=menu)
        try:
            with launch(exe, paths, root / "profile", out, result) as w:
                w.wait_for(c.name, Access.TAB)
                w.button(c.name, Access.TAB)
                only(w, "c1.txt", "c2.txt")
                if selected:
                    w.button("c2.txt", Access.ENTRY)
                    until(lambda: focus(w) == ["c2.txt"], "Missing initial row focus", 3)
                wanted = {"c1.txt": False, "c2.txt": selected}
                until(lambda: inspect_selection(w, wanted) == wanted, "Initial selection", 3)
                observe(w, "01-neighbor")

                # A horizontal arrow first proves that the strip owns the keys.
                w.button(a.name, Access.TAB)
                title(w, a.name)
                w.key(wc.VK_RIGHT)
                title(w, b.name)
                only(w, "b.txt")
                until(lambda: focus(w) == [b.name], "Middle tab is not focused", 3)
                state = observe(w, "02-middle")
                require(state["tabs"] == [a.name, b.name, c.name], "Unexpected initial tab order")
                require(inspect_selection(w, ["b.txt"]) == {"b.txt": False},
                        "A member in the closing tab is selected")
                require(focus(w) == [b.name] and w.wait_for(b.name, Access.TAB).focus,
                        "Lost tab focus before close")
                if menu:
                    w.key(wc.VK_APPS)
                    w.wait_for("关闭标签", Access.MENU)
                    w.key(wc.VK_ESCAPE)
                    until(lambda: focus(w) == [b.name], "Menu dismissal lost tab focus", 3)
                    w.key(wc.VK_APPS)
                    w.button("关闭标签", Access.MENU)
                else:
                    w.key(wc.VK_DELETE)
                w.absent(b.name)
                title(w, c.name)
                only(w, *wanted)
                closed = observe(w, "03-after-close")
                selection = inspect_selection(w, wanted)

                # Even a selected tab can be reported as UIA's default focus
                # when the list has no cursor. Test where the arrow really goes.
                w.key(wc.VK_LEFT)
                until(lambda: any((i.name == "a.txt" or i.focus and i.name == "c1.txt")
                                  and i.role == Access.ENTRY for i in w.ax.snapshot()),
                      "The post-close arrow reached neither the peer tab nor the first row", 3)
                moved = observe(w, "04-left")
                require(closed["focused"] == [c.name] and selection == wanted,
                        f"After close the neighbor lost tab focus or selection: {closed}, {selection}")
                require(moved["focused"] == [a.name] and moved["members"] == ["a.txt"],
                        f"Left after close did not reach the left tab: {moved}")
                title(w, a.name)
                w.key(wc.VK_RIGHT)
                title(w, c.name)
                only(w, *wanted)
                require(inspect_selection(w, wanted) == wanted, "Switching changed the selection")
                observe(w, "05-retained")
        finally:
            result["after"] = hashes(paths)
            require(result["after"] == before, "A source ZIP changed")

    return run


if __name__ == "__main__":
    raise SystemExit(main(dict(selected=scenario(), pristine=scenario(selected=False),
                               menu=scenario(menu=True))))
