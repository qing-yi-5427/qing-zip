"""Compare the same visible row across a manual refresh of a synthetic ZIP."""
from functools import partial

from browser import hashes, view
from workbench import Access, launch, main, require, until
from workbench_large_list import build, item, unchanged
from workbench_list_focus import inspect_selection


def scenario(exe, root, out, result, *, icons):
    sample = build(root, "刷新位置.zip", item)
    before = hashes([sample])
    notice = "正在刷新目录…"
    with launch(exe, [sample], root/"profile", out, result) as w:
        name = item(0)
        w.wait_for(name, Access.ENTRY)
        if icons:
            view(w, "大图标")
            w.wait_for("缩小图标", Access.BUTTON)
        initial = result["initial"] = w.wait_for(name, Access.ENTRY).rect
        w.shot("01-initial")
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("刷新", Access.MENU)

        def during():
            items = w.ax.snapshot()
            if not any(i.name == notice for i in items):
                return False
            result['during'] = next((i.rect for i in items if i.role == Access.ENTRY and i.name == name), False)

            return result['during']

        until(during, "No row observed during refresh", 5)
        active = result["during"]
        w.shot("02-refresh", 0)
        w.absent(notice)
        w.absent("归档已变更，刷新后再操作")
        final = result["final"] = w.wait_for(name, Access.ENTRY).rect
        w.shot("03-ready")
        require(initial == final == active, f"Unstable row position: {initial} {active} {final}")
        w.button(name, Access.ENTRY)
        until(lambda: inspect_selection(w, [name]) == {name: True}, "Missing row selection")
        w.shot("04-selected")
    unchanged(sample, before, result)


if __name__ == "__main__":
    raise SystemExit(main({"details": partial(scenario, icons=False), "icons": partial(scenario, icons=True)}))
