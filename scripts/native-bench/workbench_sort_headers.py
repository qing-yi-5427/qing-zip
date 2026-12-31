"""Verify column heading identity and consecutive sort/search/tab actions.

No global input. Only two generated ZIP files in each isolated case's own
temporary directory. The single ASCII search character is posted only after
the owned app's search editor is confirmed as the focused UIA element.
"""
from __future__ import annotations

from browser import entries, hashes, only, zip_file
from workbench import Access, cached_observation, launch, main, require, until
from workbench_focus import focus

HEADING = "按名称排序"
FIND = "搜索名称或路径"
FIRST = ("v-a.txt", "v-b.txt", "v-c.txt")
OTHER = ("d.txt", "e.txt")


@cached_observation
def runtime_id(w):
    ax = w.ax
    ax.app.check(ax.hwnd)
    children = ax.root.FindAllBuildCache(ax.api.TreeScope_Children, ax.filter, ax.query)
    found = []
    for i in range(children.Length):
        node = children.GetElement(i)
        if (node.CachedProcessId == ax.app.pid and node.CachedControlType == Access.BUTTON
                and node.CachedName == HEADING):
            found.append(list(node.GetRuntimeId()))
    require(len(found) == 1, "Missing or ambiguous column heading")
    return found[0]


def order(w, expected):
    def visible():
        return [name for name, _ in sorted(entries(w), key=lambda pair: pair[1][1])]

    until(lambda: visible() == list(expected), f"Expected visible order {expected}", 4)
    w.record.setdefault("orders", []).append(visible())


def run(exe, root, out, result, large):
    members = {name: b"first" for name in FIRST}
    if large:
        members.update({f"x-{i:05d}.txt": b"item" for i in range(20_000)})
    first = zip_file(root, "first.zip", members)
    other = zip_file(root, "other.zip", {name: b"other" for name in OTHER})
    before = hashes([first, other])
    with launch(exe, [first, other], root/"profile", out, result) as w:
        w.wait_for(other.name, Access.TAB)
        w.button(first.name, Access.TAB)
        w.wait_for(FIRST[0], Access.ENTRY)
        ids = w.record["headings"] = {"initial": runtime_id(w)}
        w.button(FIRST[1], Access.ENTRY)
        w.wait_for("解压选中", Access.BUTTON)
        ids["selection"] = runtime_id(w)
        w.shot("01-selected")
        if large:
            w.button(FIND, Access.EDIT)
            sort = w.ax.point(HEADING, Access.BUTTON)
            switch = w.ax.point(other.name, Access.TAB)
            until(lambda: focus(w) == [FIND], "Unconfirmed search focus", 2)
            w.input.text("v")
            w.input.click(*sort)
            w.input.click(*switch)
            w.record["actions"].append(["search-sort-switch", "v", sort, switch])
        else:
            w.button(HEADING, Access.BUTTON)
            order(w, FIRST[::-1])
            w.button(other.name, Access.TAB)
        only(w, *OTHER)
        order(w, OTHER)
        ids["other"] = runtime_id(w)
        w.shot("02-other")
        w.button(first.name, Access.TAB)
        order(w, FIRST[::-1])
        ids["return"] = runtime_id(w)
        w.shot("03-sorted")
        sort = w.ax.point(HEADING, Access.BUTTON)
        w.input.click(*sort)
        w.input.click(*sort)
        w.record["actions"].append(["sort-twice", sort])
        w.shot("04-repeat")
        order(w, FIRST[::-1])
        ids["repeat"] = runtime_id(w)
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("刷新", Access.MENU)
        w.absent("选中项的更多操作")
        w.absent("清除搜索")
        w.absent("刷新")
        if large:
            w.wait_for("x-19999.txt", Access.ENTRY)
        else:
            order(w, FIRST[::-1])
        w.shot("05-refreshed")
        ids["refresh"] = runtime_id(w)
        require(ids["initial"] == ids["selection"] == ids["return"] == ids["repeat"],
                "Same listing changed the heading identity")
        require(ids["initial"] != ids["other"], "Two tabs shared a sort target")
        require(ids["initial"] != ids["refresh"], "Refresh retained an old sort target")
    require(hashes([first, other]) == before, "Sorting changed the ZIP files")
    result.update(originals=before, count=len(members))


def identity(exe, root, out, result):
    run(exe, root, out, result, False)


def combined(exe, root, out, result):
    run(exe, root, out, result, True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (identity, combined)}))
