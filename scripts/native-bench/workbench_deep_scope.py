"""Selection, folder and whole ZIP scopes in the deep-extraction menu.

All archive bytes are generated under the private workbench temporary root.
The nested payload, outer sibling and independent directory have distinct bytes.
"""
from functools import partial

import win32con as wc

from browser import hashes, zip_file
from creation_controls import seed
from workbench import Access, archive, launch, main, require, until
from workbench_scope import roomy

INSIDE = b"nested item from selected.zip"
PEER = b"another file in that directory"
OTHER = b"unrelated root member"
DEEP = "调整深度解压限制"


def check_scope(w, kind):
    expected = {"selection": "已选 1 项", "folder": "当前目录", "all": "整个压缩包"}[kind]
    until(lambda: any(i.name.startswith("解压范围 " + expected)
                      and (kind != "folder" or "reports" in i.name) for i in w.ax.snapshot()),
          "Unexpected extraction scope")
    w.wait_for(DEEP, Access.BUTTON)
    w.absent("深度解压并回收原包")


def exercise(kind, exe, root, out, result):
    profile = root/"profile"
    seed(profile, sameFolder=True, overwrite="error", reduceMotion=True,
         deepExtract=False, openAfter=False, closeAfter=False)
    source = zip_file(root, "deck.zip", {
        "reports/selected.zip": archive({"inside.txt": INSIDE}),
        "reports/peer.txt": PEER, "leave.txt": OTHER,
    })
    before = hashes([source])
    wanted = {"inside.txt": INSIDE}
    if kind != "selection":
        wanted["peer.txt"] = PEER
    if kind == "all":
        wanted["leave.txt"] = OTHER
    verb = {"selection": "深度解压选中项…",
            "folder": "深度解压当前目录…", "all": "整包深度解压…"}[kind]
    dest = root/source.stem

    def files():
        return [p for p in dest.rglob("*") if p.is_file()]

    with launch(exe, [source], profile, out, result) as w:
        w.wait_for("reports/", Access.ENTRY)
        roomy(w)
        if kind != "all":
            w.button("reports/", Access.ENTRY)
            w.key(wc.VK_RETURN)
            w.wait_for("reports/selected.zip", Access.ENTRY)
        if kind == "selection":
            w.button("reports/selected.zip", Access.ENTRY)
            w.wait_for("解压选中", Access.BUTTON)
        w.button("解压方式", Access.BUTTON)
        w.wait_for(verb, Access.MENU)
        w.shot("01-scope")
        w.button(verb, Access.MENU)
        check_scope(w, kind)
        w.shot("02-review")
        if kind == "selection":
            w.button("解压范围 已选 1 项")
            w.button("整个压缩包", Access.MENU)
            check_scope(w, "all")
            w.button("解压范围 整个压缩包")
            w.button("已选 1 项", Access.MENU)
            check_scope(w, "selection")
        require(not dest.exists(), "Review created output")
        w.button("解压", Access.BUTTON)
        until(lambda: any(i.role == Access.BUTTON and i.name.startswith("深度解压  ·  deck.zip")
                          and i.name.endswith("已完成") for i in w.ax.snapshot()),
              "No completed deep extraction", 45)
        require(len(files()) == len(wanted), "Selection was expanded or reduced")
        require({p.name: p.read_bytes() for p in files()} == wanted, "Wrong nested bytes")
        result["files"] = sorted(p.relative_to(dest).as_posix() for p in files())
        w.shot("03-completed")
        if kind != "all":
            w.button("解压选中" if kind == "selection" else "解压目录", Access.BUTTON)
            check_scope(w, kind)
            w.shot("04-remembered")
            w.key(wc.VK_ESCAPE)
            w.button("解压方式", Access.BUTTON)
            w.button("普通解压…", Access.MENU)
            w.wait_for("解压", Access.BUTTON)
            w.absent(DEEP)
            w.key(wc.VK_ESCAPE)
    require(hashes([source]) == before, "Source changed")
    require(len(files()) == len(wanted) and {p.name: p.read_bytes() for p in files()} == wanted,
            "Output changed after completion")
    result.update(source=before, scope=kind, verified=len(wanted))


if __name__ == "__main__":
    raise SystemExit(main({name: partial(exercise, name) for name in ("selection", "folder", "all")}))
