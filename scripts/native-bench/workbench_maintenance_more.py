"""Review a sync without committing and recover two supported ZIPX members."""
from io import BytesIO
import zipfile

import win32con as wc

from host import digest
from workbench import Access, ROOT, TEXT, archive, launch, main, require, same_archive, until
from workbench_many_results import detail, put, stamps, tall, walk
from workbench_sync_review import APPROVE, CHECK, CHECKBOX, REVIEW, back, checked, start


def fresh(root):
    require(root.name.startswith("qing-native-") and str(root).isascii()
            and root.resolve(strict=True) == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Expected a fresh private TEMP directory")
    return root / "profile"


def verify_window(w, exe, profile):
    w.app.check(w.hwnd)
    require(w.app.exe == exe.resolve() and w.app.profile == profile.resolve()
            and w.record["desktop"].startswith("QzBench")
            and not w.record["webview_instrumented"]
            and (profile / ".qing-bench").read_bytes() == b"isolated-v1",
            "Private native workbench not confirmed")


def deletion_pages(exe, root, out, result):
    """Only review the plan. Never click the button to commit a sync."""
    profile = fresh(root)
    folder = root / "docs"
    folder.mkdir()
    kept = folder / "local.txt"
    put(kept, TEXT)
    obsolete = [f"docs/{n:02}-" + "archive-" * 12 + "part.txt" for n in range(1, 14)]
    scoped_out = "docs-old/" + obsolete[0].split("/")[-1]
    contents = {"keep.txt": TEXT, scoped_out: b"sibling", "docs/local.txt": TEXT}
    contents.update({name: bytes([n]) for n, name in enumerate(reversed(obsolete))})
    source = root / "scope.zip"
    put(source, archive(contents))
    before = stamps([source, kept])

    def inspect(i):
        full = obsolete[i]
        leaf = full.split("/")[-1]
        require(detail(w, leaf, full) == leaf + "\n" + full, "Stale or out-of-scope full name")

    def review():
        w.button(CHECK, Access.BUTTON)
        w.wait_for(REVIEW)
        w.wait_for("将删除包内 13 项。提交时会再次核对来源与原包。")
        w.wait_for(APPROVE, CHECKBOX)
        require(checked(w) == 0, "A previous review authorized this list")

    with launch(exe, [source], profile, out, result) as w:
        verify_window(w, exe, profile)
        tall(w, 930)
        start(w, root)
        review()
        w.button(obsolete[0].split("/")[-1], Access.ENTRY)
        walk(w, len(obsolete), inspect)
        w.button(APPROVE, CHECKBOX)
        until(lambda: checked(w) == 1, "Checkbox did not change")
        back(w)
        review()
        w.key(wc.VK_END)
        inspect(-1)
        w.shot("04-revisited")
        back(w)
        w.key(wc.VK_ESCAPE)
        w.wait_for("keep.txt", Access.ENTRY)
    require(stamps([source, kept]) == before and set(folder.iterdir()) == {kept}
            and set(root.iterdir()) == {folder, profile, source}, "Cancelled review modified inputs")
    same_archive(source, contents)
    result.update(reviewed=len(obsolete), approval_reset=True, original_and_inputs_preserved=True)


def mixed_zipx(exe, root, out, result):
    """Use ordinary library-generated records. Omit the index before first publication."""
    profile = fresh(root)
    source = root / "mixed.zipx"
    target = root / "mixed - 已修复.zip"
    stream = BytesIO()
    valid = {"first.txt": TEXT, "last.txt": b"deflate after an unsupported record"}
    with zipfile.ZipFile(stream, "w") as z:
        z.writestr("first.txt", valid["first.txt"], compress_type=zipfile.ZIP_STORED)
        z.writestr("middle.txt", b"intentionally unsupported BZip2", compress_type=zipfile.ZIP_BZIP2)
        z.writestr("last.txt", valid["last.txt"], compress_type=zipfile.ZIP_DEFLATED)
    with zipfile.ZipFile(stream) as z:
        require(z.testzip() is None and z.getinfo("middle.txt").compress_type == 12,
                "Fixture must be complete before omitting the central directory")
        payload = stream.getvalue()[:z.start_dir]
    require(payload.count(b"PK\x03\x04") == 3, "Unexpected embedded local header")
    put(source, payload)
    before = stamps([source])
    with launch(exe, [], profile, out, result) as w:
        verify_window(w, exe, profile)
        w.button("工具箱")
        w.button("修复 ZIP")
        require(w.wait_for("损坏的压缩包", Access.EDIT).focus, "Input not focused")
        w.input.text(str(source))
        w.key(wc.VK_END)
        w.button("开始恢复")
        w.wait_for("已恢复 2 项  ·  跳过 1 条记录")
        w.wait_for("原包  已保留")
        w.wait_for("跳过    不支持此压缩方式", Access.ENTRY)
        require(any(row.name.startswith("状态  部分完成") for row in w.ax.snapshot()),
                "Partial recovery appeared as complete")
        w.shot("01-partial")
        same_archive(target, valid)
        w.button("打开修复包")
        w.wait_for(target.name, Access.TAB)
        w.wait_for("first.txt", Access.ENTRY)
        w.wait_for("last.txt", Access.ENTRY)
        w.absent("middle.txt")
        w.shot("02-verified")
    require(set(root.iterdir()) == {profile, source, target}
            and stamps([source]) == before, "Source changed or unexpected output")
    same_archive(target, valid)
    result.update(source_unchanged=True, verified=sorted(valid), skipped_method=12,
                  original_sha256=digest(source), recovered_sha256=digest(target))


if __name__ == "__main__":
    raise SystemExit(main({"deletion_pages": deletion_pages, "mixed_zipx": mixed_zipx}))
