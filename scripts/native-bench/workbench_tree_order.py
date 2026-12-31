"""Visual order of archive folder names in an isolated GPUI workbench.

UIA traversal order is incidental. Compare actual vertical coordinates, even
for a locale where the Chinese folders happen to sort in byte order.
"""
from functools import partial

import win32con as wc

from browser import TREE_ITEM, hashes, only, zip_file
from workbench import Access, launch, main, require, until


def ordered(w, names, prefix):
    only(w, *(prefix + name + "/" for name in names))
    for name in names:
        w.wait_for(name, TREE_ITEM)
    result = {}

    def read():
        items = w.ax.snapshot()
        tree = sorted((item.rect[1], item.name) for item in items
                      if item.role == TREE_ITEM and item.name in names)
        table = sorted((item.rect[1], item.name[len(prefix):-1]) for item in items
                       if item.role == Access.ENTRY and item.name.startswith(prefix)
                       and item.name.endswith("/"))
        result.update(tree=tree, table=table)
        return (len({y for y, _ in tree}) == len({y for y, _ in table}) == len(names)
                and {x for _, x in tree} == {x for _, x in table} == set(names))

    until(read, "Folder labels did not receive distinct row bounds")
    return result


def check(rows):
    a, b = ([name for _, name in rows[part]] for part in ("tree", "table"))
    require(a == b, f"Tree and table disagree {rows}")


def compare(layout, exe, root, out, result):
    top = ("alpha", "Zed", "Books") if layout == "ascii" else ("海报", "历史版本", "资料")
    child = ("draft", "Review", "Edition") if layout == "ascii" else ("收藏", "备份", "初稿")
    data = {name + "/note.txt": name.encode("utf8") for name in top[:2]}
    parent = top[-1] + "/"
    data.update({parent + name + "/document.txt": name.encode("utf8") for name in child})
    sample = zip_file(root, "order.zip", data)
    before = hashes([sample])
    with launch(exe, [sample], root / "profile", out, result) as w:
        result["top"] = ordered(w, top, "")
        w.shot("01-root")
        check(result["top"])
        w.button(top[-1], TREE_ITEM)
        result["nested"] = ordered(w, child, parent)
        w.shot("02-nested")
        check(result["nested"])
        w.key(wc.VK_LEFT)
        w.absent(child[0])
        only(w, *(parent + name + "/" for name in child))
        w.key(wc.VK_RIGHT)
        check(ordered(w, child, parent))
        w.button(child[0], TREE_ITEM)
        only(w, parent + child[0] + "/document.txt")
        w.key(wc.VK_BACK)
        check(ordered(w, child, parent))
        w.button("order.zip", TREE_ITEM)
        check(ordered(w, top, ""))
        w.shot("03-return")
    require(hashes([sample]) == before, "Original archive changed")
    result.update(layout=layout, collapse=True, history=True, preserved=before)


if __name__ == "__main__":
    raise SystemExit(main({k: partial(compare, k) for k in ("ascii", "chinese")}))
