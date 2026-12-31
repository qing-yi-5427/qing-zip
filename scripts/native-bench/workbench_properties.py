"""Read archive and member properties on private, disposable ZIP and TAR inputs.

No shell, clipboard, encryption, writes by the application, file transfers,
links, special files or registry actions. Replace only this script's own ZIP.
"""
from __future__ import annotations

import io
import tarfile

import win32con as wc

from browser import hashes, only, zip_file
from workbench import Access, archive, launch, main, require, same_archive, until


def bundle(root):
    return zip_file(root, "清单.zip", {
        "a.txt": b"abc", "b.txt": b"12345", "folder/": b"", "folder/nested.bin": b"1234567"
    })


def summary(w, source):
    w.wait_for("压缩包属性")
    w.wait_for("压缩包路径  " + str(source))
    w.wait_for("文件  3 个文件，1 个显式文件夹")
    w.wait_for("已知大小  15 字节")
    w.wait_for("加密项  0")


def zip_report(w, size):
    w.wait_for(f"当前文件大小  {size} 字节")
    until(lambda: any(i.name.lower() == "格式  zip" for i in w.ax.snapshot()),
          "The ZIP format header is missing")


def archive_properties(w):
    # Small windows collapse the archive toolbar. The selection menu also
    # offers properties but refers to individual entries, not the archive.
    if any(i.role == Access.BUTTON and i.name == "属性" for i in w.ax.snapshot()):
        return "属性", Access.BUTTON
    w.button("压缩包更多操作", Access.BUTTON)
    return "压缩包属性", Access.MENU


def archive_and_history(exe, root, out, result):
    source = bundle(root)
    before = hashes([source])
    size = source.stat().st_size
    with launch(exe, [source], root/"profile", out, result) as w:
        w.button("a.txt", Access.ENTRY)
        w.button(*archive_properties(w))
        summary(w, source)
        zip_report(w, size)
        w.shot("01-whole")
        w.key(wc.VK_ESCAPE)
        w.button("选中项的更多操作", Access.BUTTON)
        w.button("属性", Access.MENU)
        w.wait_for("压缩包路径  " + str(source))
        w.wait_for("包内路径  a.txt")
        w.wait_for("已知大小  3 字节")
        w.shot("02-file")
        w.key(wc.VK_ESCAPE)
        w.button("任务", Access.BUTTON)
        w.button("详情", Access.BUTTON)
        summary(w, source)
        zip_report(w, size)
        w.shot("03-history")
        w.key(wc.VK_ESCAPE)
    require(hashes([source]) == before, "Reading properties modified the archive")
    result.update(originals=before, source_bytes=size, files=3, explicit_folders=1, known=15)


def changed_source(exe, root, out, result):
    source = bundle(root)
    replacement = zip_file(root, "current.zip", {"new.txt": b"replacement"})
    expected = replacement.read_bytes()
    with launch(exe, [source], root/"profile", out, result) as w:
        w.wait_for("a.txt", Access.ENTRY)
        require(source.parent == replacement.parent == root and source != replacement,
                "Unexpected replacement location")
        replacement.replace(source)
        w.button(*archive_properties(w))
        summary(w, source)
        until(lambda: any("压缩包已变化或无法确认版本" in i.name for i in w.ax.snapshot()),
              "A replacement must not supply properties for the old listing")
        require(not any(i.name.startswith(("当前文件大小  ", "格式  "))
                        for i in w.ax.snapshot()), "Technical headers leaked between revisions")
        w.shot("01-rejected")
        w.key(wc.VK_ESCAPE)
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("刷新", Access.MENU)
        only(w, "new.txt")
        w.button(*archive_properties(w))
        w.wait_for("文件  1 个文件，0 个显式文件夹")
        w.wait_for(f"已知大小  {len(b'replacement')} 字节")
        zip_report(w, len(expected))
        w.shot("02-refreshed")
        w.key(wc.VK_ESCAPE)
    require(source.read_bytes() == expected, "The replacement ZIP changed")
    result.update(replacement=hashes([source]), original_headers_rejected=True)


def integrity(exe, root, out, result, before_check):
    source = bundle(root)
    replacement = zip_file(root, "current.zip", {"current.txt": b"current"})
    expected = replacement.read_bytes()
    with launch(exe, [source], root/"profile", out, result) as w:
        w.wait_for("a.txt", Access.ENTRY)
        require(source.parent == replacement.parent == root and source != replacement,
                "Unexpected replacement location")
        if before_check:
            replacement.replace(source)
            w.button("检查", Access.BUTTON)
            until(lambda: any("压缩包已变化或无法确认版本" in i.name for i in w.ax.snapshot()),
                  "A valid replacement must not pass for a different reviewed ZIP")
            w.wait_for("关闭详情，回到原标签页，在“压缩包更多操作”中刷新后再试。")
            w.absent("完整性检查通过。")
            w.absent("重试")
            w.shot("01-refused")
            w.key(wc.VK_ESCAPE)
        else:
            w.button("检查", Access.BUTTON)
            w.button("任务", Access.BUTTON)
            until(lambda: any("检查完整性" in i.name and "已完成" in i.name for i in w.ax.snapshot()),
                  "A reviewed ZIP did not complete verification")
            w.button("详情", Access.BUTTON)
            w.wait_for("完整性检查通过。")
            w.shot("01-verified")
            w.key(wc.VK_ESCAPE)
            w.button(source.name, Access.TAB)
            w.wait_for("a.txt", Access.ENTRY)
            replacement.replace(source)
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("刷新", Access.MENU)
        only(w, "current.txt")
        if before_check:
            w.button("检查", Access.BUTTON)
        w.button("任务", Access.BUTTON)
        until(lambda: any("检查完整性" in i.name and "已完成" in i.name for i in w.ax.snapshot()),
              "The accepted verification result is missing")
        if before_check:
            until(lambda: any("检查完整性" in i.name and "失败" in i.name for i in w.ax.snapshot()),
                  "The stale verification was not preserved separately")
        else:
            w.button("详情", Access.BUTTON)
            w.wait_for("完整性检查通过。")
            w.wait_for("此结果对应发起检查时的压缩包版本。")
        w.shot("02-history")
        if not before_check:
            w.key(wc.VK_ESCAPE)
    require(source.read_bytes() == expected, "Verification modified the replacement ZIP")
    result.update(replacement=hashes([source]), changed_before_check=before_check)


def changed_before_test(exe, root, out, result):
    integrity(exe, root, out, result, True)


def changed_after_test(exe, root, out, result):
    integrity(exe, root, out, result, False)


def shared(exe, root, out, result):
    source = root/"shared.tar.gz"
    with source.open("xb") as output:
        with tarfile.open(mode="w:gz", fileobj=output, format=tarfile.USTAR_FORMAT) as z:
            for name, data in (("book.txt", b"test"), ("notes.txt", b"plain text")):
                info = tarfile.TarInfo(name)
                info.size = len(data)
                z.addfile(info, io.BytesIO(data))
    before = hashes([source])
    size = source.stat().st_size
    with launch(exe, [source], root/"profile", out, result) as w:
        only(w, "book.txt", "notes.txt")
        w.button("book.txt", Access.ENTRY)
        w.button("选中项的更多操作", Access.BUTTON)
        w.button("属性", Access.MENU)
        w.wait_for("压缩后  共享压缩")
        w.wait_for("已知大小  4 字节")
        w.wait_for(f"整包大小  {size} 字节")
        w.shot("01-shared")
        w.key(wc.VK_ESCAPE)
    require(hashes([source]) == before, "A shared stream changed during read")
    result.update(originals=before, member_bytes=4, source_bytes=size)


def offset(exe, root, out, result):
    """A text preamble relocates a valid ordinary ZIP, with no executable stub."""
    from workbench_properties_sessions import scroll_to_line

    preamble = b"Archive listing test\r\n" * 17
    contents = {"part.txt": b"payload"}
    body = archive(contents)
    source = root / "prefixed.zip"
    with source.open("xb") as file:
        file.write(preamble + body)
    before = hashes([source])
    same_archive(source, contents)
    with launch(exe, [source], root/"profile", out, result) as w:
        w.wait_for("part.txt", Access.ENTRY)
        w.button(*archive_properties(w))
        zip_report(w, len(preamble) + len(body))
        w.wait_for(f"物理大小  {len(body)} 字节")
        scroll_to_line(w, f"偏移  {len(preamble)} 字节", "01-offset")
        w.key(wc.VK_ESCAPE)
        w.wait_for("part.txt", Access.ENTRY)
    require(hashes([source]) == before, "Inspection changed the ZIP")
    result.update(offset=len(preamble), physical=len(body), originals=before)


def dismiss(exe, root, out, result):
    source = bundle(root)
    before = hashes([source])
    with launch(exe, [source], root/"profile", out, result) as w:
        w.wait_for("a.txt", Access.ENTRY)
        x, y = w.ax.point(*archive_properties(w))
        # Queue Esc immediately behind the click. Sleeping for a normal
        # screenshot would let a small archive finish before dismissal.
        w.input.click(x, y)
        w.record["actions"].append(["属性", x, y])
        w.key(wc.VK_ESCAPE)
        w.button("任务", Access.BUTTON)
        until(lambda: any("已取消" in i.name for i in w.ax.snapshot()),
              "The interrupted property query did not reach cancellation")
        w.absent("压缩包属性")
        w.shot("01-cancelled")
        w.button("详情", Access.BUTTON)
        summary(w, source)
        require(not any(i.name.startswith("当前文件大小  ") for i in w.ax.snapshot()),
                "A cancelled task published a result")
        w.shot("02-history")
        w.key(wc.VK_ESCAPE)
    require(hashes([source]) == before, "Cancelling a read modified its input")
    result.update(originals=before, cancelled=True)


if __name__ == "__main__":
    raise SystemExit(main({fn.__name__: fn for fn in
                           (archive_and_history, changed_source, changed_before_test,
                            changed_after_test, shared, offset, dismiss)}))
