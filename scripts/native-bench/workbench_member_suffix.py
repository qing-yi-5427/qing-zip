"""N01. Automatic opening needs a real suffix, explicit inspection does not.

Use a generated parent and harmless in-memory child on a private desktop.
No external documents, shell, clipboard, passwords or writeback.
"""
import json
import time

import win32con as wc

from browser import hashes, title, zip_file
from preview import close, has
from workbench import Access, archive, launch, main, require, same_archive, until
from workbench_sessions import tabs


def inspect_member(exe, root, out, result, name, *, automatic=False, explicit=False):
    leaf = "inner-note.txt"
    contents = {name: archive({leaf: b"notes"}) if automatic or explicit else b"no extension\n",
                "parent.txt": b"parent note"}
    parent = zip_file(root, "sample.zip", contents)
    original = hashes([parent])
    profile = root / "profile"
    with launch(exe, [parent], profile, out, result) as w:
        title(w, parent.name)
        def double_click():
            x, y = w.ax.point(name, Access.ENTRY)
            first = w.input.click(x, y)
            time.sleep(.095)
            second = w.input.click(x, y)
            w.record["actions"].append(["double", name, x, y, round((second - first)*1000, 2)])
            require(0 < second - first < .5, "Expected two consecutive clicks on the member")

        if automatic:
            double_click()
        else:
            w.button(name, Access.ENTRY)
            w.submit()
        if not automatic:
            w.wait_for("解压此项", Access.BUTTON)
            has(w, "此文件暂不支持内嵌预览")
            w.shot("01-file")
            close(w, name)
            tabs(w, [parent.name])
            title(w, parent.name)
        if explicit:
            w.button("选中项的更多操作", Access.BUTTON)
            w.button("作为压缩包打开", Access.MENU)
        if automatic or explicit:
            w.wait_for(leaf, Access.ENTRY)
            tabs(w, [parent.name, name])
            title(w, name)
            w.shot("02-inner")
            if automatic:
                w.button(parent.name, Access.TAB)
                title(w, parent.name)
                double_click()
                w.wait_for(leaf, Access.ENTRY)
                tabs(w, [parent.name, name])
                title(w, name)
                w.shot("02-reused")
            w.key(wc.VK_F4)
            w.wait_for("parent.txt", Access.ENTRY)
            tabs(w, [parent.name])
            until(lambda: not list((profile / "temp").rglob(name)),
                  "Private child did not close")
        w.shot("03-parent")
    settings = profile / "local/qing-zip/native/settings-v1.json"
    recent = json.loads(settings.read_bytes())["preferences"]["recent"]
    require(recent == [str(parent)], "Unexpected temporary archive in recent files")
    require(hashes([parent]) == original and set(root.iterdir()) == {profile, parent},
            "Unexpected change in the parent directory")
    same_archive(parent, contents)
    result.update(member=name, explicit=explicit, automatic=automatic, source=original)


def plain(exe, root, out, result):
    inspect_member(exe, root, out, result, "zip")


def explicit(exe, root, out, result):
    inspect_member(exe, root, out, result, "tar", explicit=True)


def automatic(exe, root, out, result):
    inspect_member(exe, root, out, result, "Inner.ZiP", automatic=True)


if __name__ == "__main__":
    raise SystemExit(main(dict(plain=plain, explicit=explicit, automatic=automatic)))
