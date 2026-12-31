"""Private-desktop checks of the canonical image chooser and its cursor.

Generate only ordinary, deterministic ZIP entries. Do not use an external
viewer. UIA observation time includes dispatch and probes, not presentation.
"""
import zipfile

import win32con as wc

from creation_controls import seed
from host import digest
from metrics import competing_compilers
from pair_probe import begin_job, end_job, observe
from preview import BLUE, GREEN, RED, VIOLET, frame, menu, png, sample
from preview_grid import settled
from workbench import Access, launch, main, require, until


COUNT = 100_000
ARCHIVE_SHA256 = "b8d8752be6e2d21cb0a7cb82ed541f51c3c23bd3d1f77e89eccb794e6f3ba0e1"
FIRST = "相片-00000.png"
LAST = "相片-99999.png"
NOTE = f"{COUNT} 张图片    ·    当前目录优先"


def large_archive(root):
    data = png(64, 48, GREEN)
    start = png(150, 128, RED)
    end = png(160, 104, BLUE)
    target = root / "相册.zip"
    with zipfile.ZipFile(target, "x") as z:
        for i in range(COUNT):
            name = f"相片-{i:05}.png"
            info = zipfile.ZipInfo(name, date_time=(2025, 8, 18, 9, 30, 0))
            z.writestr(info, start if i == 0 else end if i == COUNT-1 else data)
    return target


def chooser(items):
    entries = sorted((i for i in items if i.role == Access.ENTRY),
                     key=lambda i: (i.rect[1], i.rect[0]))
    return dict(notes=sum(i.name == NOTE for i in items), names=[i.name for i in entries],
                focused=[i.name for i in entries if i.focus])


def matches(state, *, tail=False):
    names = state["names"]
    begin = COUNT - len(names) if tail else 0
    return (state["notes"] == 1 and 4 <= len(names) < 24 and
            names == [f"相片-{i:05}.png" for i in range(begin, begin + len(names))] and
            state["focused"] == [LAST if tail else FIRST])


def wait_chooser(w, initial):
    event = observe(w, initial, "图片预览…", chooser, matches, 20)
    return dict(visible=len(event["readings"][-1][2]["names"]), **event)


def measure(w, _sample, row):
    w.ax.find(FIRST, Access.ENTRY, timeout=48)
    w.wait_for("按名称排序", Access.BUTTON)
    w.button("压缩包更多操作", Access.BUTTON)
    point = w.ax.point("图片预览…", Access.MENU)
    row["compilersBefore"] = competing_compilers()
    row["point"] = point
    settled(w.app)
    begin_job(w.app, row)
    row["open"] = wait_chooser(w, w.input.click(*point))
    settled(w.app)
    end_job(w.app, row)
    row["compilersAfter"] = competing_compilers()
    require(row["process_starts"] == 0, "Unexpected worker during enumeration")
    w.shot("01-chooser")
    w.key(wc.VK_END)
    w.wait_for(LAST, Access.ENTRY)
    w.absent(FIRST)

    def at_end():
        row["tail"] = chooser(w.ax.snapshot())
        return matches(row["tail"], tail=True)

    until(at_end, "Missing consecutive, focused final image rows")
    w.shot("02-end")


def large(exe, root, out, result):
    source = large_archive(root)
    before = digest(source)
    profile = root/"profile"
    seed(profile, theme="light", reduceMotion=True)
    with launch(exe, [source], profile, out, result) as w:
        measure(w, source, result)
        w.button("预览", Access.BUTTON)
        frame(w, 160, 104, BLUE, "03-last")
        w.key(wc.VK_RIGHT)
        frame(w, 150, 128, RED, "04-wrap")
        w.key(wc.VK_ESCAPE)
        w.wait_for(NOTE)
        w.wait_for(FIRST, Access.ENTRY)
        w.absent(LAST)
        w.shot("05-restore")
        w.key(wc.VK_ESCAPE)
        w.wait_for("按名称排序", Access.BUTTON)
    require(digest(source) == before, "Image archive changed")
    result.update(rows=COUNT, archive=before, lastVerified=True, wrapped=True)


def direct(exe, root, out, result):
    source = sample(root, "画册.zip", {
        "B/重复.png": png(211, 98, GREEN),
        "A/首张.png": png(192, 101, RED),
        "A/重复.png": png(173, 124, BLUE),
        "画作.png": png(184, 123, VIOLET),
    })
    before = digest(source)
    with launch(exe, [source], root/"profile", out, result) as w:
        w.wait_for("A/", Access.ENTRY)
        w.button("A", 50024)
        w.button("A/重复.png", Access.ENTRY)
        menu(w)
        frame(w, 173, 124, BLUE, "01-direct")
        for width, height, color, label in [
            (211, 98, GREEN, "02-other"),
            (184, 123, VIOLET, "03-root"),
            (192, 101, RED, "04-first"),
            (173, 124, BLUE, "05-same"),
        ]:
            w.key(wc.VK_RIGHT)
            frame(w, width, height, color, label)
        w.key(wc.VK_ESCAPE)
        w.wait_for("A/重复.png", Access.ENTRY)
        w.absent("返回压缩包")
        w.key(wc.VK_SPACE)
        frame(w, 173, 124, BLUE, "06-open")
        w.key(wc.VK_LEFT)
        frame(w, 192, 101, RED, "07-previous")
        w.key(wc.VK_LEFT)
        frame(w, 184, 123, VIOLET, "08-back-wrap")
    require(digest(source) == before, "Navigation changed the source")
    result.update(archive=before, selected=True, backwards=True, wrapped=True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (large, direct)}))
