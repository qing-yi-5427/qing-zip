"""Real GPUI archive edits and reviews on disposable, unmarked ZIPs only."""
from io import BytesIO
import os
import zipfile

import win32con as wc
import win32gui

from host import digest
from workbench import Access, TEXT, archive, launch, main, require, same_archive, until

DOCUMENT = "说明.txt"
CONTENTS = {DOCUMENT: TEXT, "空文件": b"", "同伴.bin": bytes(range(256))}
COMMENT = "交接 📁\r\n路径 C:\\new\\notes\n末行"


def stamp(file):
    return digest(file), file.stat().st_mtime_ns


def commented(root, comment):
    path = root/"交接记录.zip"
    contents = BytesIO(archive(CONTENTS))
    with zipfile.ZipFile(contents, "a") as folder:
        folder.comment = comment
    path.write_bytes(contents.getvalue())
    return path


def edit(w):
    w.wait_for(DOCUMENT, Access.ENTRY)
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("压缩包注释…", Access.MENU)
    w.wait_for("ZIP 注释")


def review(w):
    edit(w)
    require(w.wait_for("注释", Access.EDIT).focus, "Comment field should be ready to type")
    w.wait_for("保存", Access.BUTTON)


def comment_body(file):
    with zipfile.ZipFile(file) as z:
        raw = z.comment
    return file.read_bytes()[:-(2+len(raw))], raw


def comment(exe, root, out, result):
    sample = commented(root, COMMENT.encode())
    before = stamp(sample)
    body, _ = comment_body(sample)
    with launch(exe, [sample], root/"profile", out, result) as w:
        review(w)
        w.shot("01-original")
        w.input.text("abandoned replacement")
        w.key(wc.VK_ESCAPE)
        w.absent("ZIP 注释")
        require(stamp(sample) == before, "Cancel changed the ZIP")
        review(w)
        w.button("保存", Access.BUTTON)
        w.wait_for("注释未变，已保留原包。")
        require(stamp(sample) == before, "Unchanged text rewrote the archive")
        review(w)
        w.key(wc.VK_RIGHT)
        w.key(wc.VK_RETURN)
        w.wait_for("注释", Access.EDIT)
        w.input.text("Line ")
        for ch in "补充":
            w.app.check(w.hwnd)
            win32gui.PostMessage(w.hwnd, wc.WM_CHAR, ord(ch), 1)
        w.key(wc.VK_HOME)
        w.input.text("+")
        w.key(wc.VK_END)
        w.input.text(r"\n")
        w.key(wc.VK_UP)
        w.key(wc.VK_END)
        w.input.text("!")
        w.key(wc.VK_DOWN)
        w.key(wc.VK_END)
        w.input.text(".")
        w.shot("02-multiline")
        w.button("保存", Access.BUTTON)
        until(lambda: stamp(sample)[0] != before[0], "Comment was not updated")
        w.wait_for(DOCUMENT, Access.ENTRY)
        require(comment_body(sample)[0] == body, "Archive metadata or compressed payload changed")
        w.shot("03-list")
    expected = COMMENT + "!\r\n+Line 补充\\n."
    raw = comment_body(sample)[1]
    try:
        text = raw.decode("utf8")
    except UnicodeDecodeError:
        text = raw.decode("mbcs")
    require(text == expected, f"Comment did not round trip: {text!r}")
    same_archive(sample, CONTENTS)
    with launch(exe, [sample], root/"restart", out, result) as w:
        review(w)
        w.shot("04-reopened")
        w.key(wc.VK_ESCAPE)
    result.update(preserved_body=True, cancelled=True, no_op=True, mixed_endings=True,
                  unicode=True, literal_slash_n=True, sha256=digest(sample))


def binary(exe, root, out, result):
    sample = commented(root, b"header\0tail")
    before = stamp(sample)
    with launch(exe, [sample], root/"profile", out, result) as w:
        edit(w)
        w.wait_for("注释含有二进制数据。为保留原始内容，已停用编辑。")
        w.absent("保存")
        w.shot("01-read-only")
        w.key(wc.VK_ESCAPE)
        w.wait_for(DOCUMENT, Access.ENTRY)
    require(stamp(sample) == before, "Binary comment was rewritten")
    result.update(binary_preserved=True)


def long_comment(exe, root, out, result):
    lines = "\n".join(f"第 {i:04} 行　{COMMENT}" for i in range(90))
    lines += "\n" + "👩‍💻 计划与说明　"*100 + "第一个终点"
    sample = commented(root, lines.encode())
    body, _ = comment_body(sample)
    with launch(exe, [sample], root/"profile", out, result) as w:
        review(w)
        w.key(wc.VK_RIGHT)
        w.key(wc.VK_PRIOR)
        w.shot("01-page")
        w.key(wc.VK_NEXT)
        w.key(wc.VK_END)
        w.input.text(" OK")
        w.shot("02-append")
        w.button("保存")
        until(lambda: comment_body(sample)[1].endswith(b" OK"), "Append after wrapping failed")
        w.wait_for(DOCUMENT, Access.ENTRY)
        w.shot("03-list")
    before, raw = comment_body(sample)
    require(before == body and raw == (lines + " OK").encode(), "Soft wraps changed stored content")
    same_archive(sample, CONTENTS)
    result.update(soft_wrap_preserved=True, comment_bytes=len(raw), body_verified=True)


def directory(exe, root, out, result):
    sample = root/"目录.zip"
    keep = {"资料集/保留.txt": TEXT, "保留.txt": b"same"}
    remove = {"资料/里面/报告.txt": b"first", "资料/空目录/": b"", "资料/另外.txt": b"second"}
    sample.write_bytes(archive(keep | remove))
    before = stamp(sample)
    with launch(exe, [sample], root/"profile", out, result) as w:
        w.button("资料/", Access.ENTRY)
        w.key(wc.VK_DELETE)
        w.wait_for("确认删除", Access.BUTTON)
        w.wait_for("将从“目录.zip”中删除 2 个文件和 3 个文件夹。")
        for row in ("文件夹  资料/", "文件夹  资料/里面/", "文件  资料/里面/报告.txt",
                    "文件夹  资料/空目录/", "文件  资料/另外.txt"):
            w.wait_for(row)
        w.absent("文件  资料集/保留.txt")
        w.shot("01-impact")
        w.key(wc.VK_RETURN)
        w.wait_for("确认删除", Access.BUTTON)
        w.key(wc.VK_ESCAPE)
        w.absent("确认删除")
        require(stamp(sample) == before, "A bare Enter or Escape deleted files")
        w.key(wc.VK_DELETE)
        w.button("确认删除", Access.BUTTON)
        until(lambda: same_archive(sample, keep), "Delete missed a child or removed a sibling")
        w.wait_for("资料集/", Access.ENTRY)
        w.absent("资料/")
        w.shot("02-result")
    with zipfile.ZipFile(sample) as z:
        require(not any(name.startswith("资料/") for name in z.namelist()), "Stale directory")
    result.update(cancelled_unchanged=True, files=2, folders=3, preserved_siblings=True)


def large_tree(exe, root, out, result):
    sample = root/"树.zip"
    with zipfile.ZipFile(sample, "x") as z:
        for i in range(100_000):
            z.writestr(f"数据/{i:06}.bin", b"1")
        z.writestr("other", b"2")
    before = stamp(sample)
    with launch(exe, [sample], root/"profile", out, result) as w:
        w.button("数据/", Access.ENTRY)
        w.key(wc.VK_DELETE)
        w.wait_for("将从“树.zip”中删除 100000 个文件和 1 个文件夹。")
        w.wait_for("文件  数据/000000.bin")
        w.shot("01-start")
        w.key(wc.VK_END)
        w.wait_for("文件  数据/099999.bin")
        w.shot("02-end")
        w.key(wc.VK_HOME)
        w.wait_for("文件夹  数据/")
        w.key(wc.VK_ESCAPE)
        w.wait_for("数据/", Access.ENTRY)
    require(stamp(sample) == before, "Cancellation changed the large ZIP")
    result.update(reviewed_descendants=100_000, paged=True, cancelled=True)


def replaced(exe, root, out, result):
    sample = commented(root, b"old")
    other = root/"other.zip"
    other.write_bytes(archive({"new.txt": b"other"}))
    before = stamp(sample)
    with launch(exe, [sample], root/"profile", out, result) as w:
        review(w)
        w.input.text("do not commit")
        require(sample.parent == other.parent == root, "Unexpected replacement fixture")
        other.replace(sample)
        os.utime(sample, ns=(before[1], before[1]))
        current = stamp(sample)
        w.button("保存")
        until(lambda: any("已变化" in i.name for i in w.ax.snapshot()),
              "Missing reason for refusing the stale edit")
        w.shot("01-refused")
        w.key(wc.VK_ESCAPE)
    require(stamp(sample) == current, "Stale comment modified the replaced ZIP")
    same_archive(sample, {"new.txt": b"other"})
    result.update(stale_blocked=True, preserved_replacement=True)


if __name__ == "__main__":
    raise SystemExit(main({fn.__name__: fn for fn in
                           (comment, binary, long_comment, directory, large_tree, replaced)}))
