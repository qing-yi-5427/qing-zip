"""Check ordinary source aliases and retained rows without committing a ZIP."""
from __future__ import annotations

import hashlib

import win32con as wc

from host import require
from workbench import Access, launch, main


def enter(w, path):
    w.button("输入路径", Access.BUTTON)
    require(w.wait_for("文件或文件夹", Access.EDIT).focus, "Path input lost focus")
    w.input.text(str(path))
    w.button("加入清单", Access.BUTTON)


def review(exe, root, out, result):
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Expected an isolated native build")
    require(str(root).isascii(), "Use an ASCII scratch root for private WM_CHAR input")
    first = root / "Source A.txt"
    second = root / "Source B.txt"
    alias = root / "sOURCE a.TXT"
    for path in (first, second):
        with path.open("xb") as target:
            target.write(path.name.encode("ascii"))

    def snapshot():
        return [dict(identity=p.stat().st_ino, modified=p.stat().st_mtime_ns,
                     sha256=hashlib.sha256(p.read_bytes()).hexdigest())
                for p in (first, second)]

    # Do not create another spelling or change any filesystem setting.
    # A case-sensitive directory cannot supply this particular fixture.
    require(alias.is_file() and first.samefile(alias), "No ordinary case alias on this volume")
    result["inputs"] = snapshot()
    with launch(exe, ["--compress-files", first], root / "profile", out, result) as w:
        w.button("文件  " + first.name, Access.ENTRY)
        w.key(wc.VK_F2)
        require(w.wait_for("包内名称", Access.EDIT).focus, "Alias input lost focus")
        w.input.text("Project/first.txt")
        w.button("确定", Access.BUTTON)
        w.wait_for("文件  Project/first.txt", Access.ENTRY)
        w.wait_for("已选 1 / 1 项")
        w.button("取消选择", Access.BUTTON)
        for i, path in enumerate((alias, first)):
            enter(w, path)
            w.wait_for("此来源已在清单中。")
            w.shot(f"0{i+1}-duplicate")
            w.key(wc.VK_ESCAPE)
            w.wait_for("共 1 项")
        enter(w, second)
        w.wait_for("共 2 项")
        w.wait_for("文件  Project/first.txt", Access.ENTRY)
        w.wait_for("文件  " + second.name, Access.ENTRY)
        w.shot("03-retained")
    require(snapshot() == result["inputs"], "One of the original inputs changed")
    require({p.name for p in root.iterdir()} == {first.name, second.name, "profile"},
            "Unexpected output from a cancelled sheet")
    result.update(duplicate_rejected=True, member_alias_preserved=True, inputs_unchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({"review": review}))
