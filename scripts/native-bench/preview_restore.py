"""Preview restoration in app-owned windows on an isolated Win32 desktop.

Only normal ZIP members manufactured here are used. No clipboard, external
viewer, file association, alternate stream, transaction or reparse operation.
"""
from __future__ import annotations

import time

import win32con as wc
import win32gui
import win32process

from host import digest
from metrics import job_memory
from preview import close, color_visible, frame, has, open_readonly, png, refresh, sample
from workbench import Access, launch, main, require, until


OLD = (152, 57, 128)
NEW = (28, 127, 84)
LARGE = 1920
CHECK = "正在核对压缩包…"
EXPIRED = "压缩包已变化或无法确认版本"


def suspend(w):
    w.app.check(w.hwnd)
    win32gui.PostMessage(w.hwnd, wc.WM_SYSCOMMAND, wc.SC_MINIMIZE, 0)
    until(lambda: win32gui.IsIconic(w.hwnd), "Preview window did not minimize")
    time.sleep(.25)


def restore(w):
    require(w.app.alive() and win32gui.IsIconic(w.hwnd) and
            win32process.GetWindowThreadProcessId(w.hwnd)[1] == w.app.pid,
            "Minimized window owner changed")
    win32gui.PostMessage(w.hwnd, wc.WM_SYSCOMMAND, wc.SC_RESTORE, 0)
    until(lambda: not win32gui.IsIconic(w.hwnd), "Preview window did not restore")
    w.app.check(w.hwnd)


def readable(w, result, forbidden=()):
    """Check complete accessibility snapshots, not independent control reads."""
    deadline = time.monotonic() + 8
    masked = 0
    while time.monotonic() < deadline:
        controls = [item.name for item in w.ax.snapshot()]
        if CHECK in controls:
            masked += 1
            for name in ["解压此项", "复制文本", "打开原图", "上一张", "下一张", *forbidden]:
                require(not any(name in control for control in controls),
                        f"Disclosed {name} while checking revision")
        elif "解压此项" in controls:
            result.setdefault("observed_check_snapshots", []).append(masked)
            return controls
        time.sleep(.005)
    raise TimeoutError("Preview verification never finished")


def text_position(exe, root, out, result):
    name = "索引.txt"
    lines = [f"row-{i:04d}  露台与白蔷薇" for i in range(900)]
    source = sample(root, "文本.zip", {name: "\n".join(lines).encode()})
    original = digest(source)
    with launch(exe, [source], root/"profile", out, result) as w:
        open_readonly(w, name)
        w.wait_for("复制文本", Access.BUTTON)
        w.key(wc.VK_END)
        has(w, lines[-1])
        w.shot("01-end")
        initial = w.wait_for(lines[-1]).rect
        suspend(w)
        restore(w)
        controls = readable(w, result, ["row-"])
        require("复制文本" in controls, "Missing verified text copy action")
        final = w.wait_for(lines[-1]).rect
        require(initial == final, f"Scroll offset changed: {initial} -> {final}")
        w.shot("02-end-restored")
        w.button("解压此项")
        w.wait_for("解压当前文件")
        w.key(wc.VK_ESCAPE)
        readable(w, result, ["row-"])
        require(initial == w.wait_for(lines[-1]).rect, "Text moved after returning from extract sheet")
        w.shot("03-extract-back")
        close(w, name)
    require(digest(source) == original, "Text restoration modified the source")
    result.update(source=original, end_rect=initial, rows=len(lines))


def picture(exe, root, out, result):
    name, note = "天空.png", "笔记.txt"
    source = sample(root, "天空.zip", {name: png(LARGE, LARGE, OLD), note: b"intact-note"})
    original = digest(source)
    memory = {}
    with launch(exe, [source], root/"profile", out, result) as w:
        open_readonly(w, name)
        frame(w, LARGE, LARGE, OLD, "01-large")
        memory["before"] = job_memory(w.app)
        for i in (1, 2):
            suspend(w)
            memory[f"suspended-{i}"] = job_memory(w.app)
            restore(w)
            controls = readable(w, result)
            require("打开原图" in controls and "下一张" in controls,
                    "Image commands did not return after successful check")
            frame(w, LARGE, LARGE, OLD, f"02-restored-{i}")
            memory[f"restored-{i}"] = job_memory(w.app)
        # Dismiss promptly. A result belonging to the old sheet may not
        # replace the next text view, regardless of whether it won the race.
        suspend(w)
        restore(w)
        close(w, name)
        open_readonly(w, note)
        has(w, "intact-note")
        w.shot("03-closed")
        w.wait_for("复制文本", Access.BUTTON)
        require(not color_visible(w, OLD), "The previous texture appeared in the new sheet")
        close(w, note)
    require(digest(source) == original, "Picture restoration modified the source")
    result.update(source=original, restores=2, closed_before_next_preview=True, memory=memory)


def picture_changed(exe, root, out, result):
    name = "天空.png"
    source = sample(root, "天空.zip", {name: png(500, 250, OLD)})
    replacement = sample(root, "更新.zip", {name: png(460, 280, NEW)})
    before, after = digest(source), digest(replacement)
    with launch(exe, [source], root/"profile", out, result) as w:
        open_readonly(w, name)
        frame(w, 500, 250, OLD, "01-original")
        suspend(w)
        require(source.resolve() == root.resolve()/"天空.zip" and digest(source) == before,
                "Unexpected temporary archive")
        # A plain in-place edit of this scenario's newly created file.
        with source.open("r+b") as stream:
            stream.write(replacement.read_bytes())
            stream.truncate()
        require(digest(source) == after, "Failed to replace the test payload")
        restore(w)
        has(w, EXPIRED)
        for label in ["解压此项", "打开原图", "上一张", "下一张"]:
            w.absent(label)
        require(not color_visible(w, OLD) and not color_visible(w, NEW),
                "Unverified image shown after an archive edit")
        w.shot("02-expired")
        close(w, name)
        refresh(w)
        w.shot("03-refreshed", .5)
        open_readonly(w, name)
        frame(w, 460, 280, NEW, "04-current")
        require(not color_visible(w, OLD), "Old image retained after refresh")
    require(digest(source) == after and digest(replacement) == after, "Unexpected file change")
    result.update(previous=before, current=after, rejected=True)


if __name__ == "__main__":
    raise SystemExit(main({f.__name__: f for f in (text_position, picture, picture_changed)}))
