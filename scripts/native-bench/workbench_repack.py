"""Keep the foreground draft while a read-only archive finishes extracting."""
from io import BytesIO
import tarfile
import time

import win32con as wc

from host import digest
from workbench import Access, Window, launch, main, require, same_archive, same_tree, until
from workbench_tools import field, has


def fixture(root, count):
    path = root / "report.tar.gz"
    expected = {f"report-{n:05}.txt": f"original contents {n}\n".encode()
                for n in range(count)}
    with tarfile.open(path, "x:gz", compresslevel=1, format=tarfile.USTAR_FORMAT) as tar:
        for name, data in expected.items():
            header = tarfile.TarInfo(name)
            header.size = len(data)
            header.mtime = 1728489600
            tar.addfile(header, BytesIO(data))
    return path, digest(path), expected


def begin(w):
    w.wait_for("report-00000.txt", Access.ENTRY)
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("解压后重新打包…", Access.MENU)
    w.wait_for("完整解压")
    w.shot("01-review", .35)
    w.button("完整解压")
    w.wait_for("转到后台")


CONTINUE = "从解出目录新建压缩包…"
LABEL = "重新打包前解压  ·  report.tar.gz"


def background(exe, root, out, result):
    path, original, files = fixture(root, 16000 if Window.functional_delay >= .1 else 6200)
    draft = root / "draft.bin"
    draft.write_bytes(bytes(range(251)) * 11)
    saved = digest(draft)
    dest = root / "report.tar-解包"
    with launch(exe, [path], root / "profile", out, result) as w:
        started = time.monotonic()
        deadline = started + 105
        begin(w)
        w.button("转到后台")
        w.button("工具箱", Access.BUTTON)
        w.button("分割文件", Access.BUTTON)
        field(w, "来源文件", draft)
        require(len(w.app.pids()) > 1, "Repack worker finished before input")
        w.shot("02-other", .01)
        # Closing the codec is not the end of verified publication. Use the
        # same absolute deadline for the child and the owning job, including
        # the time spent editing the foreground draft. Keep the old ten-
        # second post-draft boundary observable in the functional receipt.
        until(lambda: len(w.app.pids()) == 1, "Repack worker did not exit",
              deadline - time.monotonic())
        exited = time.monotonic()
        time.sleep(.55)
        require(w.wait_for("来源文件", Access.EDIT).focus, "Draft lost focus")
        w.wait_for("每块大小", Access.EDIT)
        w.shot("03-returned")
        require(not list(root.glob("*.zip")), "Output created before confirmation")
        w.button("开始")
        w.wait_for("原始字节  " + str(draft.stat().st_size))
        w.wait_for("SHA-256  " + saved)
        w.shot("04-draft-result")
        w.key(wc.VK_ESCAPE)
        # Read the new tree before issuing the next gesture. A late draft
        # completion can retire the previous UIA fragment during the first read.
        Access.read_fragment(lambda: w.wait_for("任务", Access.BUTTON), record=result)
        w.button("任务", Access.BUTTON)
        history = time.monotonic()
        until(lambda: has(w, LABEL + "  ·  已完成"), "Repack not marked as completed",
              deadline - history)
        finished = time.monotonic()
        require(finished <= deadline, "Repack was not complete within the shared deadline")
        result.update(child_observed_ms=round(1000 * (exited - started), 2),
                      completion_observed_ms=round(1000 * (finished - started), 2),
                      history_wait_ms=round(1000 * (finished - history), 2),
                      over_previous_history_timeout=finished - history > 10)
        w.button("详情  ·  " + LABEL, Access.BUTTON)
        w.wait_for(CONTINUE, Access.BUTTON)
        w.shot("05-history")
        w.button(CONTINUE, Access.BUTTON)
        w.wait_for("开始压缩", Access.BUTTON)
        w.shot("06-create")
        w.key(wc.VK_ESCAPE)
        w.wait_for(CONTINUE, Access.BUTTON)
        require(not list(root.glob("*.zip")), "Cancelling created an archive")
        same_tree(dest, files)
        w.button(CONTINUE, Access.BUTTON)
        w.button("开始压缩", Access.BUTTON)
        until(lambda: len(list(root.glob("*.zip"))) == 1 and len(w.app.pids()) == 1,
              "No new ZIP after confirmation", 105)
        created = next(root.glob("*.zip"))
        same_archive(created, {dest.name + "/" + k: v for k, v in files.items()})
        w.shot("07-created")
    same_tree(dest, files)
    require(digest(path) == original and digest(draft) == saved, "Input changed")
    result.update(sha256=original, kept_input=saved, draft_split=True, files=len(files),
                  created=digest(created), cancelled_before_confirmation=True)


def cancel(exe, root, out, result):
    path, original, files = fixture(root, 14500 if Window.functional_delay >= .1 else 5000)
    dest = root / "report.tar-解包"
    with launch(exe, [path], root / "profile", out, result) as w:
        begin(w)
        w.button("取消任务", Access.BUTTON)
        until(lambda: has(w, "状态  已取消"), "Repack cancellation was not reported", 90)
        w.absent(CONTINUE)
        w.absent("开始压缩")
        w.shot("02-cancelled")
    require(not list(root.glob("*.zip")), "Created a ZIP after cancellation")
    left = {f.relative_to(dest).as_posix(): f.read_bytes()
            for f in dest.rglob("*") if f.is_file()}
    require(all(files.get(name) == data for name, data in left.items()), "Unexpected residue")
    require(digest(path) == original, "Changed input")
    result.update(sha256=original, left_verified=len(left), no_zip=True)


if __name__ == "__main__":
    raise SystemExit(main({f.__name__: f for f in (background, cancel)}))
