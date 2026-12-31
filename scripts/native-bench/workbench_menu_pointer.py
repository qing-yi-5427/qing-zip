"""S02 mouse-activated submenus, parent restoration and keyboard continuation.

Run on a fresh ordinary ZIP inside the existing private workbench host.
No application command is activated outside opening or dismissing menus.
"""
from functools import partial

import win32con as wc

from browser import hashes, only, zip_file
from workbench import Access, ROOT, launch, main, require, until
from workbench_focus import focus
from workbench_list_focus import inspect_selection

ENTRY, PEER = "brief.txt", "other.md"
BACK = "返回上一级"


def page(w, expected, *, nested, absent):
    # Check focus, header visibility and the vanished page in one snapshot.
    def present():
        items = w.ax.snapshot()
        return ([(i.role, i.name) for i in items if i.focus] == [(Access.MENU, expected)]
                and sum(i.role == Access.BUTTON and i.name == BACK for i in items) == int(nested)
                and not any(i.role == Access.MENU and i.name == absent for i in items))
    until(present, f"Menu did not focus {expected} or the previous page is still active", 4)


def probe(row, exe, root, out, result):
    require(root.name.startswith("qing-native-")
            and root.resolve() == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Expected new private evidence TEMP")
    source = zip_file(root, "menu.zip", {ENTRY: b"local entry", PEER: b"not selected"})
    profile, before = root / "profile", hashes([source])
    expected = {ENTRY: row, PEER: False}
    trigger, branch, child = (("选中项的更多操作", "更多选择", "全选") if row
                              else ("列表和视图设置", "工具栏", "标准"))
    with launch(exe, [source], profile, out, result) as w:
        only(w, ENTRY, PEER)
        if row:
            w.button(ENTRY, Access.ENTRY)
            w.wait_for(trigger, Access.BUTTON)
        require(inspect_selection(w, expected) == expected, "Unexpected initial selection")
        w.button(trigger, Access.BUTTON)
        w.wait_for(branch, Access.MENU)
        # Do not put the keyboard cursor on the branch before clicking it.
        require(branch not in focus(w), "Parent cursor already on the target branch")
        w.shot("01-open")
        w.button(branch, Access.MENU)
        page(w, child, nested=True, absent=branch)
        w.shot("02-child")
        w.button(BACK, Access.BUTTON)
        page(w, branch, nested=False, absent=child)
        w.shot("03-return")
        # Re-enter via Right without reselecting. An old parent cursor would
        # fail this step or open a different menu.
        w.key(wc.VK_RIGHT)
        page(w, child, nested=True, absent=branch)
        w.key(wc.VK_ESCAPE)
        page(w, branch, nested=False, absent=child)
        w.key(wc.VK_ESCAPE)
        until(lambda: not any(i.role == Access.MENU or i.name == BACK for i in w.ax.snapshot()),
              "A menu or back header remained visible")
        only(w, ENTRY, PEER)
        require(inspect_selection(w, expected) == expected, "Back navigation changed selection")
        result.update(parent=branch, reopened=child, focused_after_close=focus(w))
        w.shot("04-dismissed")
    require(hashes([source]) == before and set(root.iterdir()) == {profile, source},
            "Menu navigation touched the original or created output")
    result.update(originals=before, preserved_selection=True)


if __name__ == "__main__":
    raise SystemExit(main({"view_mouse": partial(probe, False),
                           "selection_mouse": partial(probe, True)}))
