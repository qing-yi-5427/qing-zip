"""Focus a visible item on a verified app window without clicking it.

Generate plain ZIP members and directories in a private profile. This covers
the archive list and tiles and both file panes. Never initiate a transfer.
"""
from __future__ import annotations

import hashlib

from browser import view
from workbench import Access, archive, launch, main, require, until
from workbench_focus import focus
from workbench_focus_windows import expect_focus, files, row, selected


def visible_items(w, names, *, selection=False):
    """Use one cache per observation so two rows never come from separate draws."""
    ax = w.ax
    api = ax.api
    wanted = set(names)
    require(wanted, "No expected list items")
    query = ax.query
    if selection:
        query = ax.client.CreateCacheRequest()
        for prop in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId,
                     api.UIA_ControlTypePropertyId, api.UIA_SelectionItemIsSelectedPropertyId,
                     api.UIA_IsSelectionItemPatternAvailablePropertyId):
            query.AddProperty(prop)

    def read():
        ax.app.check(ax.hwnd)
        children = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
        matches = {}
        for i in range(children.Length):
            node = children.GetElement(i)
            if node.CachedProcessId != ax.app.pid or node.CachedControlType != Access.ENTRY:
                continue
            name = node.CachedName
            if name not in wanted:
                continue
            require(name not in matches, f"Ambiguous list item {name}")
            if selection:
                available = node.GetCachedPropertyValue(api.UIA_IsSelectionItemPatternAvailablePropertyId)
                value = node.GetCachedPropertyValue(api.UIA_SelectionItemIsSelectedPropertyId)
                require(available is True and type(value) is bool, f"Missing SelectionItem for {name}")
                matches[name] = value
            else:
                matches[name] = node
        require(matches.keys() == wanted, f"Missing list items {wanted - matches.keys()}")
        return matches

    return ax.read_fragment(read, record=w.record)


def item(w, name):
    return visible_items(w, [name])[name]


def inspect_selection(w, names):
    """Inspect SelectionItem separately from HasKeyboardFocus."""
    observed = visible_items(w, names, selection=True)
    w.record.setdefault("selections", []).append(observed)
    return observed


def set_focus(w, name):
    node = item(w, name)
    record = dict(target=name, focusable=bool(node.CurrentIsKeyboardFocusable), before=focus(w))
    w.record.setdefault("set_focus", []).append(record)
    w.app.check(w.hwnd)
    node.SetFocus()
    w.record["actions"].append(["SetFocus", name])
    try:
        until(lambda: focus(w) == [name], "No focus change", 1)
    except TimeoutError:
        pass
    if record["before"] == [name]:
        # A repeated SetFocus can match before delivery. Let the next draw
        # happen before checking the row identity and the selection again.
        w.shot("02-repeat")
    record.update(after=focus(w), runtime_id=list(item(w, name).GetRuntimeId()))
    return record


def verify(result):
    actions = result["set_focus"]
    require(all(a["focusable"] and a["after"] == [a["target"]] for a in actions),
            f"SetFocus did not move the keyboard cursor: {actions}")
    require(actions[0]["runtime_id"] == actions[1]["runtime_id"],
            "Repeated focus on the same row replaced its identity")


def archive_focus(exe, root, out, result, tiles):
    path = root/"items.zip"
    names = [f"row-{i:03d}.txt" for i in range(64)]
    original = archive({name: b"row" for name in names})
    with path.open("xb") as output:
        output.write(original)
    a, b, c = names[:3]
    checks = {"选择 "+a: 1, "选择 "+b: 1, "选择 "+c: 0}
    with launch(exe, [path], root/"profile", out, result) as w:
        w.wait_for(a, Access.ENTRY)
        if tiles:
            view(w, "大图标")
            w.wait_for("缩小图标", Access.BUTTON)
        w.button(a, Access.ENTRY)
        w.button("选择 "+b)
        expect_focus(w, b)
        selected(w, checks)
        w.shot("01-selected")
        for target in [c, c, a]:
            set_focus(w, target)
            selected(w, checks)
        w.shot("03-focus")
        result["set_focus"] = w.record["set_focus"]
    require(path.read_bytes() == original, "SetFocus changed the archive")
    result["original"] = hashlib.sha256(original).hexdigest()
    verify(result)


def details(exe, root, out, result):
    archive_focus(exe, root, out, result, False)


def tiles(exe, root, out, result):
    archive_focus(exe, root, out, result, True)


def panes(exe, root, out, result):
    with files(exe, root, out, result) as (w, _):
        left, left_file = row(w, "左", "inside"), row(w, "左", "keep.txt")
        right, right_file = row(w, "右", "outside"), row(w, "右", "fixture.zip")
        w.button(left, Access.ENTRY)
        w.button(right_file, Access.ENTRY)
        expect_focus(w, right_file)
        expected = {left: True, left_file: False, right: False, right_file: True}
        require(inspect_selection(w, expected) == expected, "Missing initial pane selections")
        w.shot("01-selected")
        for target in [left_file, left_file, right]:
            set_focus(w, target)
            require(inspect_selection(w, expected) == expected, "SetFocus selected a different row")
        w.shot("03-focus")
        result["set_focus"] = w.record["set_focus"]
    verify(result)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (details, tiles, panes)}))
