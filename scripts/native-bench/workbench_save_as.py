"""Save an unchanged archive under a new name, including stale/replaced sources."""
import os

import win32con as wc

from host import digest
from workbench import Access, TEXT, archive, launch, main, require, same_archive, until
from workbench_sessions import (close_window, context, edit, editor_launch, finish_helper,
                                inside, layers, open_layers, rename, sessions, setup_editor, tabs)

NAME = "说明.txt"
ACCEPT = "保存副本"


def setup(root):
    path = root/"案卷.v2.zip"
    path.write_bytes(archive({NAME: TEXT}))
    return path, root/"案卷.v2 - 副本.zip"


def signature(file):
    return digest(file), file.stat().st_mtime_ns


def review(w, *, inner=False):
    w.wait_for(NAME, Access.ENTRY)
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("另存为…", Access.MENU)
    w.wait_for(ACCEPT, Access.BUTTON)
    field = "保存位置" if inner else "文件名"
    require(w.wait_for(field, Access.EDIT).focus, "Missing initial destination focus")


def save(w, path):
    w.button(ACCEPT, Access.BUTTON)
    until(path.is_file, "No new file appeared")
    w.absent(ACCEPT)
    w.wait_for(NAME, Access.ENTRY)


def standard(exe, root, out, result):
    path, target = setup(root)
    before = signature(path)
    with launch(exe, [path], root/"profile", out, result) as w:
        review(w)
        w.shot("01-review")
        w.key(wc.VK_ESCAPE)
        w.absent(ACCEPT)
        require(not target.exists(), "Cancelled save published a file")
        review(w)
        save(w, target)
        w.shot("02-saved")
    require(signature(path) == before and digest(target) == before[0], "Unexpected bytes")
    same_archive(target, {NAME: TEXT})
    result.update(protected=True, copied_sha256=before[0])


def conflict(exe, root, out, result):
    path, target = setup(root)
    before = signature(path)
    fresh = root/"another copy.zip"
    require(str(fresh).isascii(), "Use the private ASCII fixture driver")
    with launch(exe, [path], root/"profile", out, result) as w:
        review(w)
        target.write_bytes(b"reserved by another application")
        held = signature(target)
        w.button(ACCEPT)
        w.wait_for("目标已存在，未覆盖任何文件")
        w.shot("01-refused")
        require(signature(target) == held, "Collision changed the reviewed destination")
        w.key(wc.VK_ESCAPE)
        w.absent(ACCEPT)
        review(w)
        # Typing a base name must keep the extension and the parent directory.
        w.input.text("another copy")
        save(w, fresh)
        w.shot("02-retargeted")
    require(signature(path) == before and signature(target) == held and digest(fresh) == before[0],
            "Source or destination was not preserved")
    same_archive(fresh, {NAME: TEXT})
    result.update(collision_preserved=True, copied_sha256=before[0])


def replaced(exe, root, out, result):
    path, target = setup(root)
    before = signature(path)
    replacement = root/"second.zip"
    replacement.write_bytes(archive({NAME: b"other content"}))
    with launch(exe, [path], root/"profile", out, result) as w:
        review(w)
        require(path.parent == replacement.parent == root, "Unexpected fixture location")
        # Substitute only the ordinary disposable input under this fixture root.
        replacement.replace(path)
        os.utime(path, ns=(before[1], before[1]))
        changed = signature(path)
        require(before[0] != changed[0], "Fixture replacement had no effect")
        w.button(ACCEPT)
        w.wait_for("压缩包已变化或无法确认版本。请刷新后重新选择。")
        w.shot("01-refused")
        w.key(wc.VK_ESCAPE)
        w.absent(ACCEPT)
    require(not target.exists() and signature(path) == changed, "Stale selection was used")
    same_archive(path, {NAME: b"other content"})
    result.update(changed_source_refused=True, output_absent=True)


def nested(exe, root, out, result):
    path = root/"outer.zip"
    child = archive({NAME: TEXT})
    path.write_bytes(archive({"inner.zip": child, "side.txt": b"leave in place"}))
    target = root/"inner.zip"
    before = signature(path)
    with launch(exe, [path], root/"profile", out, result) as w:
        inside(w, "inner.zip", NAME)
        review(w, inner=True)
        w.button(ACCEPT)
        w.wait_for("请选择保存位置，或拖入一个文件夹。")
        w.shot("01-empty")
        require(w.wait_for("保存位置", Access.EDIT).focus, "Invalid destination lost focus")
        w.input.text(str(root))
        save(w, target)
        w.shot("02-inner")
    require(signature(path) == before and target.read_bytes() == child, "Inner archive changed")
    same_archive(target, {NAME: TEXT})
    result.update(outer_preserved=True, exported_sha256=digest(target))


def directory_claim(exe, root, out, result):
    path, target = setup(root)
    before = signature(path)
    with launch(exe, [path], root/"profile", out, result) as w:
        review(w)
        target.mkdir()
        w.button(ACCEPT)
        w.wait_for("目标已存在，未覆盖任何文件")
        w.shot("01-occupied")
        w.key(wc.VK_ESCAPE)
        w.absent(ACCEPT)
    require(signature(path) == before and target.is_dir() and not any(target.iterdir()),
            "A typed filename was reinterpreted as a destination folder")
    result.update(folder_unchanged=True, original_unchanged=True)


def split(exe, root, out, result):
    from workbench_options import volumes
    volumes(exe, root, out, result)
    parts = sorted(p for p in root.iterdir() if p.is_file())
    require(len(parts) == 3, "Unexpected volume count after creation")
    hashes = [signature(path) for path in parts]
    with launch(exe, [parts[0]], root/"opened", out, result) as w:
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("另存为…", Access.MENU)
        w.wait_for("分卷压缩包不能单独另存一卷。")
        w.absent(ACCEPT)
        w.shot("04-unsupported")
    require([signature(p) for p in sorted(root.iterdir()) if p.is_file()] == hashes,
            "Unexpected output or changed volume")
    result.update(single_volume_refused=True, volume_set_unchanged=True)


def copy_review(w, parent_button, directory):
    w.button(parent_button, Access.BUTTON)
    w.wait_for(ACCEPT, Access.BUTTON)
    require(w.wait_for("保存位置", Access.EDIT).focus, "Expected an empty folder field")
    w.input.text(str(directory))


def chain(exe, root, out, result):
    sample, original = layers(root)
    target = root/"inner.zip"
    with launch(exe, [sample], root/"profile", out, result) as w:
        open_layers(w)
        rename(w, "old.txt", "new.txt")
        context(w, "inner.zip", Access.TAB)
        w.button("关闭全部标签", Access.MENU)
        w.wait_for("保存并继续")
        copy_review(w, "另存副本", root)
        w.shot("01-copy")
        w.key(wc.VK_ESCAPE)
        w.wait_for("保存并继续")
        require(not target.exists(), "Cancelling the pending export created a file")
        copy_review(w, "另存副本", root)
        w.button(ACCEPT, Access.BUTTON)
        w.wait_for("保存并继续")
        w.wait_for("已另存  " + str(target))
        same_archive(target, {"new.txt": TEXT, "sibling.bin": b"unchanged"})
        require(sample.read_bytes() == original, "Export incorrectly updated the outer archive")
        w.shot("02-still-pending")
        w.button("放弃更改…")
        w.button("放弃更改并关闭")
        tabs(w, [])
    same_archive(target, {"new.txt": TEXT, "sibling.bin": b"unchanged"})
    require(sample.read_bytes() == original, "Closing the chain modified the outer archive")
    result.update(exported_sha256=digest(target), cancel_returned=True, outer_untouched=True,
                  export_kept_closing_pending=True)


def external(exe, root, out, result):
    # The only process outside the application here is our local fixture.
    # It runs in the same job and is explicitly stopped before writing again.
    profile = root/"profile"
    helper = setup_editor(profile, result)
    member = "edit.txt"
    sample = root/"outside.zip"
    sample.write_bytes(archive({member: TEXT, "untouched": b"same"}))
    before = signature(sample)
    target = root/member
    second = "外部编辑第二次保存".encode()
    later = "恢复列表打开后又有变化".encode()
    with editor_launch(exe, sample, profile, helper, out, result) as w:
        path, pid = edit(w, member, "from the private editor")
        finish_helper(w, path, pid)
        copy_review(w, "另存副本", root)
        path.write_bytes(second)
        w.button(ACCEPT)
        w.wait_for("工作副本已变化，未另存。请返回后重新选择。")
        require(not target.exists(), "Newer editor revision exported silently")
        w.shot("01-stale")
        w.key(wc.VK_ESCAPE)
        copy_review(w, "另存副本", root)
        w.button(ACCEPT)
        w.wait_for("检查更改")
        w.wait_for("已另存  " + str(target))
        require(target.read_bytes() == second, "Working copy was not exported")
        w.shot("02-working")
        w.key(wc.VK_ESCAPE)
        close_window(w)
        w.wait_for("写回并继续")
        w.button("结束且不写回…")
        w.button("结束编辑")
        until(lambda: not w.app.alive(), "Ending external editing did not exit")
    require(signature(sample) == before and path.read_bytes() == second, "Discard lost data")
    fresh = root/"new location"
    fresh.mkdir()
    with editor_launch(exe, sample, profile, helper, out, result) as w:
        w.wait_for(member, Access.ENTRY)
        sessions(w)
        w.button("查找已保留的编辑副本")
        copy_review(w, "另存所选副本", fresh)
        path.write_bytes(later)
        w.button(ACCEPT)
        w.wait_for("编辑副本已变化，未另存。请重新打开恢复列表并核对内容。")
        require(not (fresh/member).exists(), "Retained revision exported silently")
        w.shot("03-outdated")
        w.key(wc.VK_ESCAPE)
        w.wait_for("另存所选副本")
        w.key(wc.VK_ESCAPE)
        w.button("查找已保留的编辑副本")
        copy_review(w, "另存所选副本", root)
        w.button(ACCEPT)
        w.wait_for("目标已存在，未覆盖任何文件")
        require(target.read_bytes() == second, "A previously saved revision was replaced")
        w.key(wc.VK_ESCAPE)
        copy_review(w, "另存所选副本", fresh)
        w.button(ACCEPT)
        w.absent(ACCEPT)
        w.wait_for(member, Access.ENTRY)
        w.shot("04-recovered")
    require(signature(sample) == before and (fresh/member).read_bytes() == later
            and path.read_bytes() == later and target.read_bytes() == second,
            "Working or retained file differed after restart")
    result.update(active_stale_refused=True, retained_stale_refused=True, refused_overwrite=True,
                  copy_preserved=True, original_unchanged=True, recovered_sha256=digest(fresh/member))


CASES = {case.__name__: case for case in (standard, conflict, replaced, nested, directory_claim,
                                          split, chain, external)}


if __name__ == "__main__":
    raise SystemExit(main(CASES))
