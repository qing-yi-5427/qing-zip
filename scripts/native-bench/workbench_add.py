"""Review additions, recheck sync deletions and verify the original ZIP on failures."""
import win32con as wc

from workbench import Access, TEXT, archive, launch, main, require, same_archive, until


def source(w, file):
    w.button("输入路径", Access.BUTTON)
    require(w.wait_for("文件或文件夹", Access.EDIT).focus, "New source field lost focus")
    w.input.text(str(file))
    w.button("加入清单")
    w.absent("加入清单")
    w.absent("正在核对同名项目…")


def begin(w):
    w.wait_for("keep.txt", Access.ENTRY)
    w.button("添加", Access.BUTTON)
    w.wait_for("输入路径")


def failed_retry(exe, root, out, result):
    sample = root/"add.zip"
    original = archive({"keep.txt": TEXT, "change.txt": b"first"})
    sample.write_bytes(original)
    file = root/"change.txt"
    file.write_bytes(b"new")
    folder = root/"duplicate"
    folder.mkdir()
    duplicate = folder/"CHANGE.txt"
    duplicate.write_bytes(b"another")
    with launch(exe, [sample], root/"profile", out, result) as w:
        begin(w)
        source(w, file)
        w.wait_for("添加并替换")
        w.wait_for("包内已有同名项目。change.txt")
        source(w, duplicate)
        w.wait_for("请移除来源中的重名项。change.txt")
        w.button("添加并替换")
        w.wait_for("多个来源会写入相同位置，请先移除重名项。")
        w.shot("01-duplicate")
        require(sample.read_bytes()==original, "Collision mutated the original")
        w.button("清空")
        w.absent("添加并替换")
        source(w, file)
        moved = file.with_suffix(".moved")
        file.rename(moved)
        w.button("添加并替换")
        until(lambda: any("找不到" in row.name or "不存在" in row.name or "无法读取" in row.name
                          for row in w.ax.snapshot()), "Missing source message")
        w.wait_for("添加并替换")
        w.shot("02-retry")
        require(sample.read_bytes()==original, "Failed addition mutated the original")
        moved.rename(file)
        w.button("添加并替换")
        w.absent("输入路径")
        until(lambda: same_archive(sample, {"keep.txt": TEXT, "change.txt":file.read_bytes()}),
              "Replaced file differs")
        w.wait_for("change.txt", Access.ENTRY)
        w.shot("03-updated")
    result.update(duplicate_blocked=True, failed_draft_restored=True, existing_files_checked=True)


def sync_review(exe,root,out,result):
    sample = root/"sync.zip"
    before = archive({"keep.txt":TEXT, "docs/old.txt":b"old", "docs/local.txt":b"local"})
    sample.write_bytes(before)
    docs = root/"docs"
    docs.mkdir()
    source_file = docs/"local.txt"
    source_file.write_bytes(b"updated local file")
    with launch(exe, [sample], root/"profile", out, result) as w:
        begin(w)
        source(w,docs)
        w.button("更新方式 添加并替换同名文件")
        w.button("同步所选范围",Access.MENU)
        w.button("核对同步清单")
        w.wait_for("已核对删除清单，按以上范围同步")
        w.shot("01-review")
        w.button("确认同步")
        w.wait_for("请先核对并确认删除清单。")
        w.key(wc.VK_ESCAPE)
        require(sample.read_bytes()==before, "Cancellation did not protect source archive")
        w.button("核对同步清单")
        w.button("已核对删除清单，按以上范围同步")
        source_file.write_bytes(b"replaced after review")
        w.button("确认同步")
        w.wait_for("核对同步清单")
        w.shot("02-stale")
        require(sample.read_bytes()==before, "Stale sync wrote to archive")
        w.button("核对同步清单")
        w.button("已核对删除清单，按以上范围同步")
        w.button("确认同步")
        until(lambda: same_archive(sample,{"keep.txt":TEXT,"docs/local.txt":source_file.read_bytes()}),
              "Unexpected sync result")
        w.absent("输入路径")
        w.shot("03-committed")
    result.update(explicit_confirmation=True, stale_input_blocked=True, scoped_deletion=True)


def protected_add(exe,root,out,result):
    from workbench import KEY
    import zipfile

    sample = root/"secure.zip"
    before = archive({"keep.txt":TEXT})
    sample.write_bytes(before)
    addition = root/"secret.txt"
    addition.write_bytes(b"new protected entry")
    with launch(exe, [sample], root/"profile", out, result) as w:
        begin(w)
        source(w,addition)
        w.button("为新写入的文件设置密码")
        w.button("密码",Access.EDIT)
        w.input.text(KEY)
        w.button("添加",Access.BUTTON)
        w.wait_for("两次输入的密码不一致。")
        require(sample.read_bytes()==before, "An unconfirmed password changed the original")
        require(w.wait_for("确认密码",Access.EDIT).focus, "Wrong confirmation focus")
        w.input.text(KEY)
        w.shot("01-protected")
        w.button("添加",Access.BUTTON)
        w.wait_for("secret.txt",Access.ENTRY)
        with zipfile.ZipFile(sample) as z:
            require(z.getinfo("secret.txt").flag_bits & 1, "New file was not encrypted")
            require(z.read("keep.txt")==TEXT,"Existing file was modified")
        w.shot("02-complete")
    for settings in (root/"profile").rglob("settings*.json"):
        require(KEY.encode() not in settings.read_bytes(),"Password persisted")
    result.update(new_encrypted=True, original_entry_verified=True)


if __name__ == "__main__":
    raise SystemExit(main({fn.__name__:fn for fn in (failed_retry,sync_review,protected_add)}))
