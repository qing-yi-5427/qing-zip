"""Fresh ordinary ZIPs. Verify directory activation and stale deletion refusal.

Only post mouse and key events to the verified private GPUI test window.
The only file replaced by this script is its own disposable sync.zip.
"""
import time

import win32con as wc

from browser import only
from workbench import Access, ROOT, archive, launch, main, require, same_archive
from workbench_focus import focus
from workbench_many_results import put
from workbench_sync_review import (STALE_ARCHIVE, identity, inventory, package,
                                   replace_owned)


def guard(exe, root):
    require(root.is_relative_to(ROOT / "evidence") and root.resolve(strict=True) == root
            and root.name.startswith("qing-native-") and not any(root.iterdir())
            and exe.is_relative_to(ROOT) and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Expected a local isolated test and a new empty temporary directory")


def changed(exe, root, out, result):
    guard(exe, root)
    path = root / "sync.zip"
    put(path, package("A"))
    original = identity(path)
    with launch(exe, [path], root / "profile", out, result) as w:
        w.wait_for("marker-A.txt", Access.ENTRY)
        w.button("docs/", Access.ENTRY)
        w.key(wc.VK_DELETE)
        w.wait_for("确认删除", Access.BUTTON)
        w.wait_for("文件  docs/local.txt")
        w.absent("文件  docs-old/sibling.txt")
        w.shot("01-reviewed")
        replacement = replace_owned(root, path, original, package("B"))
        w.button("确认删除", Access.BUTTON)
        w.wait_for(STALE_ARCHIVE)
        w.absent("确认删除")
        w.shot("02-refused")
        require(identity(path) == replacement, "Stale deletion modified a different revision")
    require(identity(path) == replacement and set(root.iterdir()) == {path, root / "profile"},
            "Unexpected write on shutdown")
    same_archive(path, inventory("B"))
    result.update(reviewed=original, preserved=replacement, refused=True)


def folders(exe, root, out, result):
    guard(exe, root)
    path = root / "sync.zip"
    folder_names = ("docs/", "notes/", "docs-old/")
    members = {name + leaf: (name + leaf).encode() for name in folder_names
               for leaf in ("local.txt", "new.txt")}
    members["keep.txt"] = b"same"
    put(path, archive(members))
    original = identity(path)
    with launch(exe, [path], root / "profile", out, result) as w:
        attempts = result["attempts"] = []
        for index, gap in enumerate((90, 0, 16, 0, 90, 0, 32, 0, 6, 0, 90, 0) * 2):
            only(w, *folder_names, "keep.txt")
            entry = folder_names[index % len(folder_names)]
            x, y = w.ax.point(entry, Access.ENTRY)
            x += 16 if index % 2 else -16
            start = w.input.click(x, y)
            if gap:
                time.sleep(gap / 1000)
            posted = round((w.input.key(wc.VK_RETURN) - start) * 1000, 3)
            w.record["actions"].append(["select-enter", entry, x, y, gap, posted])
            attempt = dict(name=entry, requested_ms=gap, posted_ms=posted)
            attempts.append(attempt)
            try:
                only(w, entry + "local.txt", entry + "new.txt")
            except Exception:
                attempt["focus"] = focus(w)
                attempt["properties"] = any(i.name == "所选项目属性" for i in w.ax.snapshot())
                raise
            if index in (0, 11, 23):
                w.shot(f"{index + 1:02d}-folder")
            w.key(wc.VK_BACK)
            only(w, *folder_names, "keep.txt")
            attempt["returned"] = True
    require(identity(path) == original, "Navigation changed the source")
    same_archive(path, members)
    result.update(original=original, source_unchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({"changed": changed, "folders": folders}))
