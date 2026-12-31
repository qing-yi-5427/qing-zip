"""Probe enabled history commands and the three-state select-all header on owned windows."""
import win32con as wc

from browser import TREE_ITEM, hashes, only, zip_file
from workbench import Access, cached_observation, launch, main, require, until
from workbench_focus import focus

HISTORY = ("后退", "前进", "上级目录")
HEADER = ("全选", "取消全选")
CHECK = 50002


def history(w, expected, result):
    def actual():
        items = w.ax.snapshot()
        return [i.enabled for name in HISTORY for i in items
                if i.role == Access.BUTTON and i.name == name]

    until(lambda: actual() == expected, f"Expected enabled history buttons {expected}", 3)
    result.setdefault("history", []).append(actual())


@cached_observation
def toggle_state(w):
    ax = w.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    query = ax.client.CreateCacheRequest()
    state = getattr(api, "UIA_ToggleToggleStatePropertyId", 30086)
    for key in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId,
                api.UIA_ControlTypePropertyId, state):
        query.AddProperty(key)
    nodes = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    actual = []
    for i in range(nodes.Length):
        node = nodes.GetElement(i)
        if (node.CachedProcessId == ax.app.pid and node.CachedName in HEADER
                and node.CachedControlType == CHECK):
            actual.append((node.CachedName, node.GetCachedPropertyValue(state)))
    return actual


def expect(w, value, result, focused=False):
    label = HEADER[int(value == 1)]
    until(lambda: toggle_state(w) == [(label, value)], f"Expected {label} state {value}", 3)
    if focused:
        until(lambda: focus(w) == [label], f"Header focus missing for {label}", 2)
    result.setdefault("header", []).append(dict(name=label, value=value, focus=focus(w)))


def header(exe, root, out, result):
    sample = zip_file(root, "全选.zip", {
        "文档/示例.txt": b"one", "目录.md": b"two", "索引.txt": b"three"
    })
    before = hashes([sample])
    with launch(exe, [sample], root / "profile", out, result) as w:
        w.ax.request_enablement()
        only(w, "文档/", "目录.md", "索引.txt")
        history(w, [False, False, False], result)
        expect(w, 0, result)
        w.button("索引.txt", Access.ENTRY)
        expect(w, 2, result)
        sequence = result["tab_stops"] = []
        for _ in range(50):
            w.key(wc.VK_TAB)
            sequence.append(focus(w))
            require(not set(HISTORY).intersection(sequence[-1]), "Tab reached disabled navigation")
            if sequence[-1] == [HEADER[0]]:
                break
        expect(w, 2, result, focused=True)
        w.shot("01-mixed")
        w.key(wc.VK_SPACE)
        expect(w, 1, result, focused=True)
        w.shot("02-all")
        w.key(wc.VK_RETURN)
        expect(w, 0, result, focused=True)
        w.shot("03-none")
        w.button(HEADER[0], CHECK)
        expect(w, 1, result)
        w.button(HEADER[1], CHECK)
        expect(w, 0, result)
        w.button("文档", TREE_ITEM)
        only(w, "文档/示例.txt")
        history(w, [True, False, True], result)
        w.shot("04-folder")
        w.button("后退", Access.BUTTON)
        only(w, "文档/", "目录.md", "索引.txt")
        history(w, [False, True, False], result)
        w.shot("05-back")
        w.button("前进", Access.BUTTON)
        only(w, "文档/示例.txt")
        history(w, [True, False, True], result)
        w.button("上级目录", Access.BUTTON)
        only(w, "文档/", "目录.md", "索引.txt")
        history(w, [True, False, False], result)
        w.shot("06-up")
    require(hashes([sample]) == before, "Selection or navigation changed the input")
    result.update(originals=before)


if __name__ == "__main__":
    raise SystemExit(main({"header": header}))
