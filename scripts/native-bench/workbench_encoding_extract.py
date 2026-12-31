"""Exercise explicitly chosen ZIP name encodings in the native application.

Build unflagged synthetic archives locally. Only read the sources and write
new, regular text files in the case's private temporary root. No archive
edits, shell interaction, clipboard, passwords, links or stream operations.
"""
from __future__ import annotations

import hashlib
import win32con as wc

from browser import entries, only
from creation_controls import seed
from workbench import Access, launch, main, require, same_tree, until
from workbench_encodings import CASES, open_settings, sample

KINDS = ("utf8", "gbk", "big5", "korean", "japanese", "oem", "cyrillic")


def choose(w, label, names):
    until(lambda: len(entries(w)) == len(names), "Archive listing did not settle")
    open_settings(w)
    w.button("仅当前压缩包 自动识别")
    w.button(label, Access.MENU)
    w.wait_for(names[0], 50020)
    w.wait_for(names[-1], 50020)
    w.button("应用", Access.BUTTON)
    only(w, *names)
    open_settings(w)
    w.wait_for("仅当前压缩包 " + label)
    w.wait_for(names[-1], 50020)
    w.button("取消", Access.BUTTON)
    only(w, *names)
    w.shot("01-reviewed")


def verify(w, path, names):
    w.button("检查", Access.BUTTON)
    w.button("任务", Access.BUTTON)
    until(lambda: any("检查完整性" in i.name and "已完成" in i.name for i in w.ax.snapshot()),
          "The archive integrity operation did not succeed")
    w.button("详情", Access.BUTTON)
    w.wait_for("完整性检查通过。")
    w.shot("02-tested")
    w.key(wc.VK_ESCAPE)
    w.button(path.name, Access.TAB)
    only(w, *names)


def extract_case(kind):
    codec, label, stem = CASES[kind]

    def check(exe, root, out, result):
        path = root / (kind + ".zip")
        profile = root / "profile"
        seed(profile, sameFolder=True, overwrite="error", deepExtract=False, reduceMotion=True)
        names, markers, original = sample(path, codec, stem, 3)
        target = root / path.stem
        expected = {names[1]: markers[1].encode("ascii")}
        require(not target.exists(), "Unexpected pre-existing target")
        with launch(exe, [path], profile, out, result) as w:
            choose(w, label, names)
            verify(w, path, names)
            w.button(names[1], Access.ENTRY)
            w.button("解压选中", Access.BUTTON)
            w.wait_for("解压范围 已选 1 项")
            w.wait_for("预计位置  " + str(target/names[1]))
            w.shot("03-extract")
            w.button("解压", Access.BUTTON)
            until(lambda: same_tree(target, expected), "Wrong decoded output, content or scope")
            only(w, *names)
            w.shot("04-complete")
        require(hashlib.sha256(path.read_bytes()).hexdigest() == original, "Input ZIP changed")
        require(sorted(p.name for p in target.iterdir()) == [names[1]], "Unexpected outputs")
        same_tree(target, expected)
        result.update(codec=codec, original=original, tested=True, selected=names[1],
                      output_sha256=hashlib.sha256((target / names[1]).read_bytes()).hexdigest())

    return check


if __name__ == "__main__":
    raise SystemExit(main({name: extract_case(name) for name in KINDS}))
