"""Review enclosing edits, descendants and explicit external saves together.

Only newly created ZIPs and the controlled editor in the private test profile
are used. Compare every member after publication, including untouched peers.
"""
from io import BytesIO
import zipfile

import win32con as wc

from host import digest
from workbench import Access, ROOT, TEXT, archive, launch, main, require, same_archive, until
from workbench_sessions import (close_window, edit, editor_launch, finish_helper, inside, layers,
                                rename, select_document, sessions, setup_editor, tabs)


WARNING = "下列改动也会写回。若只保留当前文件，请返回并另存副本。"


def independent(root):
    require(root.name.startswith("qing-native-") and str(root).isascii()
            and root.resolve(strict=True) == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Expected an empty private workbench fixture directory")


def local_rename(w, member, new, owner):
    select_document(w, member)
    w.key(wc.VK_F2)
    require(w.wait_for("包内完整名称", Access.EDIT).focus, "Rename focus")
    w.input.text(new)
    w.button("保存名称", Access.BUTTON)
    w.wait_for(new, Access.ENTRY)
    w.wait_for(owner + " 有尚未写回的修改")


def inspect(w, action, other, origin, shot):
    w.wait_for(action, Access.BUTTON)
    w.wait_for(WARNING)
    w.button(other, Access.ENTRY)
    w.wait_for(other + "\n" + str(origin))
    w.shot(shot)


def direct(w, additional, origin, shot):
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("保存到外层", Access.MENU)
    inspect(w, "逐层写回", additional, origin, shot)


def family(exe, root, out, result):
    independent(root)
    sample, original = layers(root)
    with launch(exe, [sample], root/"profile", out, result) as w:
        inside(w, "middle.zip", "second.txt")
        local_rename(w, "second.txt", "changed.txt", "middle.zip")
        inside(w, "inner.zip", "old.txt")
        rename(w, "old.txt", "new.txt")
        direct(w, "middle.zip", sample, "01-ancestor")
        w.key(wc.VK_ESCAPE)
        w.wait_for("new.txt", Access.ENTRY)
        require(sample.read_bytes() == original, "Cancelling changed the outer archive")

        sessions(w)
        w.button("待写回   ·   inner.zip", Access.ENTRY)
        w.button("保存到外层", Access.BUTTON)
        inspect(w, "写回原包", "middle.zip", sample, "02-panel")
        w.key(wc.VK_ESCAPE)
        w.wait_for("检查更改", Access.BUTTON)
        w.key(wc.VK_ESCAPE)
        w.wait_for("new.txt", Access.ENTRY)
        w.button("middle.zip", Access.TAB)
        w.wait_for("changed.txt", Access.ENTRY)
        direct(w, "inner.zip", str(sample) + " › middle.zip", "03-descendant")
        require(sample.read_bytes() == original, "Opening a second review wrote the original")
        w.button("逐层写回", Access.BUTTON)
        until(lambda: sample.is_file() and sample.read_bytes() != original, "No writeback", 60)
        w.absent("middle.zip 有尚未写回的修改")
        w.absent("inner.zip 有尚未写回的修改")
        tabs(w, ["outer.zip", "middle.zip", "inner.zip"])
        w.shot("04-saved")
    with zipfile.ZipFile(sample) as z:
        middle = z.read("middle.zip")
    with zipfile.ZipFile(BytesIO(middle)) as z:
        child = z.read("inner.zip")
    same_archive(sample, {"middle.zip": middle, "first.txt": b"outer"})
    same_archive(BytesIO(middle), {"inner.zip": child, "changed.txt": b"keep"})
    same_archive(BytesIO(child), {"new.txt": TEXT, "sibling.bin": b"unchanged"})
    result.update(ancestor=True, descendant=True, session_panel=True, cancelled_twice=True,
                  contents_verified=3, sha256=digest(sample))


def editor(exe, root, out, result):
    independent(root)
    sample = root / "outside.zip"
    profile = root / "profile"
    helper = setup_editor(profile, result)
    before = archive({"inner.zip": archive({"edit.txt": TEXT, "sibling.txt": b"other"}),
                      "untouched": b"keep"})
    with sample.open("xb") as stream:
        stream.write(before)
    payload = "revision · reviewed"
    with editor_launch(exe, sample, profile, helper, out, result) as w:
        inside(w, "inner.zip", "edit.txt")
        local_rename(w, "sibling.txt", "new.txt", "inner.zip")
        document, pid = edit(w, "edit.txt", payload)
        finish_helper(w, document, pid)
        w.key(wc.VK_ESCAPE)
        sessions(w)
        w.button("启动进程已退出，可能仍在编辑   ·   edit.txt", Access.ENTRY)
        w.button("保存到外层", Access.BUTTON)
        inspect(w, "写回原包", "inner.zip", sample, "01-editor")
        w.key(wc.VK_ESCAPE)
        w.wait_for("检查更改", Access.BUTTON)
        w.key(wc.VK_ESCAPE)
        w.wait_for("new.txt", Access.ENTRY)
        close_window(w)
        inspect(w, "写回并继续", "inner.zip", sample, "02-exit")
        require(sample.read_bytes() == before, "Archive changed before explicit consent")
        w.button("写回并继续", Access.BUTTON)
        until(lambda: not w.app.alive(), "Closing after writeback did not finish", 60)
    with zipfile.ZipFile(sample) as z:
        child = z.read("inner.zip")
    same_archive(sample, {"inner.zip": child, "untouched": b"keep"})
    same_archive(BytesIO(child), {"edit.txt": payload.encode(), "new.txt": b"other"})
    require(document.read_bytes() == payload.encode(), "Lost external copy")
    result.update(editor=True, closing=True, cancelled=True, retained=True,
                  contents_verified=2, sha256=digest(sample))


if __name__ == "__main__":
    raise SystemExit(main({"family": family, "editor": editor}))
