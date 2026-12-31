"""S02 private menu ownership and hierarchy.

Ordinary new ZIP only. UIA SetFocus is scoped to the two explicitly
allowed toolbar triggers under this run's window. Only focus and navigation
keys are used, never menu application, external handlers or global input.
"""
from functools import partial

import win32con as wc

from browser import hashes, only, zip_file
from workbench import Access, ROOT, launch, main, require, until
from workbench_focus import focus
from workbench_list_focus import inspect_selection

VIEW = "列表和视图设置"
PARENT = "工具栏"
CHOICE = "标准"
ENTRY = "brief.txt"
PEER = "other.md"


def focus_button(w, label=VIEW, first=PARENT):
    require(label in (VIEW, "选中项的更多操作"), "Unexpected menu trigger")
    # Name, role, process and root are checked as in workbench_focus.
    w.wait_for(label, Access.BUTTON)
    w.app.check(w.hwnd)
    ax = w.ax
    rows = ax.root.FindAllBuildCache(ax.api.TreeScope_Children, ax.filter, ax.query)
    matches = []
    for i in range(rows.Length):
        node = rows.GetElement(i)
        if (node.CachedProcessId == w.app.pid and node.CachedControlType == Access.BUTTON
                and node.CachedName == label):
            matches.append(node)
    require(len(matches) == 1, "Expected one matching button in this private window")
    w.app.check(w.hwnd)
    matches[0].SetFocus()
    w.record["actions"].append(["SetFocus", label])
    until(lambda: focus(w) == [label], "Trigger did not receive focus")
    w.key(wc.VK_RETURN)
    w.wait_for(first, Access.MENU)


def at(w, name):
    until(lambda: [(i.role, i.name) for i in w.ax.snapshot() if i.focus]
          == [(Access.MENU, name)], f"Expected menu focus on {name}", 4)


def no_popup(w, expected):
    def restored():
        items = w.ax.snapshot()
        return (not any(i.role == Access.MENU for i in items)
                and [i.name for i in items if i.focus] == [expected])
    until(restored, f"Menu did not return focus to {expected}", 4)


def enter_child(w, row):
    if row:
        w.button(ENTRY, Access.ENTRY)
        until(lambda: focus(w) == [ENTRY], "Expected list keyboard cursor")
        w.key(wc.VK_APPS)
        parent, child = "更多选择", "全选"
        w.wait_for(parent, Access.MENU)
        w.key(wc.VK_END)
    else:
        focus_button(w)
        parent, child = PARENT, CHOICE
        w.key(wc.VK_END)
        at(w, "刷新")
        w.key(wc.VK_UP)
    at(w, parent)
    w.shot("01-parent")
    w.key(wc.VK_RIGHT)
    w.wait_for(child, Access.MENU)
    w.key(wc.VK_HOME)
    at(w, child)
    w.shot("02-child")
    return parent, child


def view_checks(w):
    """Read both check states and a non-checkable command independently of focus."""
    w.app.check(w.hwnd)
    ax = w.ax
    query = ax.client.CreateCacheRequest()
    supported = getattr(ax.api, "UIA_IsTogglePatternAvailablePropertyId", 30041)
    state = getattr(ax.api, "UIA_ToggleToggleStatePropertyId", 30086)
    for prop in (ax.api.UIA_ProcessIdPropertyId, ax.api.UIA_NamePropertyId,
                 ax.api.UIA_ControlTypePropertyId, supported, state):
        query.AddProperty(prop)
    nodes = ax.root.FindAllBuildCache(ax.api.TreeScope_Children, ax.filter, query)
    result = {}
    for i in range(nodes.Length):
        node = nodes.GetElement(i)
        if (node.CachedProcessId == w.app.pid and node.CachedControlType == Access.MENU
                and node.CachedName in ("详细信息", "大图标", "刷新")):
            name = node.CachedName
            require(name not in result, "Duplicate view command")
            checkable = node.GetCachedPropertyValue(supported)
            result[name] = int(node.GetCachedPropertyValue(state)) if checkable else None
    return result


def inspect_view(w, result):
    expected = {"详细信息": 1, "大图标": 0, "刷新": None}
    w.key(wc.VK_HOME)
    at(w, "详细信息")
    until(lambda: view_checks(w) == expected, "Incorrect view option states")
    w.key(wc.VK_DOWN)
    at(w, "大图标")
    require(view_checks(w) == expected, "Keyboard cursor changed the active view")
    w.shot("01-cursor-versus-check")
    result["options_under_icon_cursor"] = expected
    w.key(wc.VK_ESCAPE)
    no_popup(w, VIEW)


def probe(kind, exe, root, out, result):
    require(root.name.startswith("qing-native-")
            and root.resolve() == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Expected new private evidence TEMP")
    source = zip_file(root, "review.zip", {ENTRY: b"focused member", PEER: b"not selected"})
    profile, before = root / "profile", hashes([source])
    row = kind in ("selection_escape", "toolbar_escape")
    with launch(exe, [source], profile, out, result) as w:
        only(w, ENTRY, PEER)
        if kind == "toolbar_escape":
            w.button(ENTRY, Access.ENTRY)
            until(lambda: focus(w) == [ENTRY], "Expected focused archive member")
            label = "选中项的更多操作"
            focus_button(w, label, "更多选择")
            w.key(wc.VK_END)
            at(w, "更多选择")
            w.shot("01-keyboard")
            w.key(wc.VK_ESCAPE)
            no_popup(w, label)
            result.update(restored=label)
        elif kind == "checks":
            focus_button(w)
            inspect_view(w, result)
        elif kind in ("view_escape", "root_left"):
            focus_button(w)
            w.key(wc.VK_END)
            at(w, "刷新")
            if kind == "root_left":
                w.key(wc.VK_LEFT)
                at(w, "刷新")
                w.shot("01-root-still-open")
            w.key(wc.VK_ESCAPE)
            no_popup(w, VIEW)
        else:
            parent, child = enter_child(w, row)
            if kind == "tab_exit":
                w.key(wc.VK_TAB)
                until(lambda: not any(i.role == Access.MENU for i in w.ax.snapshot()),
                      "Tab left a menu open")
                only(w, ENTRY, PEER)
                result["focus_after_tab"] = focus(w)
            else:
                w.key(wc.VK_ESCAPE if row else wc.VK_LEFT)
                at(w, parent)
                # The parent, not a lingering child below it, owns input.
                require(not any(i.role == Access.MENU and i.name == child
                                for i in w.ax.snapshot()), "Child stayed actionable after Back")
                w.shot("03-return")
                # The restored parent's original command must still work.
                w.key(wc.VK_RIGHT)
                w.wait_for(child, Access.MENU)
                w.key(wc.VK_ESCAPE)
                at(w, parent)
                w.key(wc.VK_ESCAPE)
                no_popup(w, ENTRY if row else VIEW)
                result.update(returned=parent, reopened=child)
        only(w, ENTRY, PEER)
        expected = {ENTRY: row, PEER: False}
        until(lambda: inspect_selection(w, expected) == expected,
              "Menu navigation altered list selection")
        w.shot("04-dismissed")
    require(hashes([source]) == before and set(root.iterdir()) == {profile, source},
            "Menu navigation touched the input or created output")
    result.update(originals=before, preserved_selection=True)


if __name__ == "__main__":
    raise SystemExit(main({key: partial(probe, key) for key in (
        "view_left", "selection_escape", "tab_exit", "view_escape", "root_left", "checks", "toolbar_escape")}))
