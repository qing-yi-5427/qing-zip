"""Read-only text selection on an owned, disposable Win32 desktop.

Before any app-private text copy, set QING_TEST_PRIVATE_TEXT_SHA256 to the
trusted native executable hash after checking ui/clipboard.rs isolation.
Use the real app's Private::Text only. Never send modifier combinations,
read the Windows clipboard, export, follow paths or submit extraction.
"""
from __future__ import annotations

import os
import time

import win32con as wc

from browser import drag
from host import digest, environment
from preview import close, controls, open_readonly, sample
from preview_restore import readable, restore, suspend
from workbench import Access, launch, main, require, until

DOC = "预览正文"
SELECTED = "复制所选文本"
ALL = "复制文本"
COPIED = "已复制预览文本。"
TEXT = "正文.txt"


def verify_private(w, exe, profile):
    w.app.check(w.hwnd)
    marker = profile / ".qing-bench"
    require(w.app.profile == profile.resolve() and marker.read_bytes() == b"isolated-v1" and
            w.record["desktop"].startswith("QzBench") and not w.record["webview_instrumented"],
            "Expected a disposable native profile")
    require(w.app.exe == exe.resolve() and
            os.getenv("QING_TEST_PRIVATE_TEXT_SHA256", "").lower() == digest(exe),
            "Expected an explicitly checked private-text executable")
    require(environment(profile.resolve(), False, None)["QING_ZIP_ISOLATED"] == "1" and
            b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Missing app-local clipboard isolation")


def point(w, name, end=False):
    l, t, r, b = w.wait_for(name, 50020).rect
    return (r - 18*w.input.scale if end else l + 4*w.input.scale, (t+b)/2)


def select(w, a, b):
    drag(w, point(w, a), point(w, b, True))
    w.wait_for(SELECTED, Access.BUTTON)
    w.absent(ALL)
    until(lambda: [i.name for i in w.ax.snapshot() if i.focus] == [DOC],
          "Mouse selection did not retain document focus")


def multiline(exe, root, out, result):
    lines = ["首行", "A\t青栀 e\u0301 🙂", "下一行", "末行"]
    displayed = "A   青栀 e\u0301 🙂"
    source = sample(root, "选择.zip", {TEXT: "\r\n".join(lines).encode()})
    before = digest(source)
    with launch(exe, [source], root/"profile", out, result) as w:
        open_readonly(w, TEXT)
        w.wait_for(ALL, Access.BUTTON)
        select(w, displayed, lines[2])
        w.shot("01-chinese")
        w.key(wc.VK_RETURN)
        w.absent("解压当前文件")
        w.wait_for(SELECTED, Access.BUTTON)
        w.key(wc.VK_LEFT)
        w.wait_for(ALL, Access.BUTTON)
        w.key(wc.VK_DOWN)
        w.key(wc.VK_END)
        w.shot("02-caret")
        select(w, displayed, lines[2])
        suspend(w)
        restore(w)
        names = readable(w, result, [DOC, SELECTED, lines[2], displayed])
        require(SELECTED in names and displayed in names, "Selection lost on restoration")
        w.shot("03-restored")
        w.button("解压此项", Access.BUTTON)
        w.wait_for("解压当前文件")
        w.key(wc.VK_ESCAPE)
        require(SELECTED in readable(w, result, [DOC, SELECTED, displayed]),
                "Selection lost after dismissing the nested sheet")
        verify_private(w, exe, root/"profile")
        w.button(SELECTED, Access.BUTTON)
        w.wait_for(COPIED)
        w.shot("04-copied")
        close(w, TEXT)
    require(digest(source) == before, "Preview changed archive")
    result.update(original=before, private_copy_notice=True)


def edge(exe, root, out, result):
    lines = [f"第{i:04}行  连续选择" for i in range(500)]
    source = sample(root, "滚动.zip", {TEXT: "\n".join(lines).encode()})
    before = digest(source)
    with launch(exe, [source], root/"profile", out, result) as w:
        w.wait_for(TEXT, Access.ENTRY)
        w.button("浅色模式", Access.BUTTON)
        w.button("深色模式", Access.BUTTON)
        w.wait_for("跟随系统", Access.BUTTON)
        open_readonly(w, TEXT)
        w.wait_for(ALL, Access.BUTTON)
        _, _, r, b = w.wait_for(DOC).rect

        def visible():
            return [n for n in controls(w) if n.endswith("连续选择")]

        initial = visible()
        require(len(initial) >= 3 and initial[0] == lines[0], "Missing initial rows")
        start = point(w, initial[len(initial)*3//4])
        drag(w, start, (r-30*w.input.scale, b+63*w.input.scale))
        w.wait_for(SELECTED, Access.BUTTON)
        until(lambda: lines[0] not in controls(w), "Edge drag did not scroll")
        last = visible()
        require(last, "All document rows disappeared")
        time.sleep(.25)
        require(visible() == last, "Scrolling continued after release")
        w.shot("01-edge")
        w.key(wc.VK_RIGHT)
        w.wait_for(ALL, Access.BUTTON)
        w.key(wc.VK_PRIOR)
        w.shot("02-back")
        close(w, TEXT)
    require(digest(source) == before, "Scrolling changed archive")
    result.update(original=before, first_visible=last[0], last_visible=last[-1])


def changed(exe, root, out, result):
    source = sample(root, "变更.zip", {TEXT: "禁止复制旧内容\n失效选区".encode()})
    replacement = sample(root, "新包.zip", {TEXT: b"replacement"})
    expected = digest(replacement)
    with launch(exe, [source], root/"profile", out, result) as w:
        open_readonly(w, TEXT)
        w.wait_for(ALL, Access.BUTTON)
        select(w, "禁止复制旧内容", "失效选区")
        verify_private(w, exe, root/"profile")
        w.button(SELECTED, Access.BUTTON)
        w.wait_for(COPIED)
        require(source.parent == replacement.parent == root and source != replacement,
                "Unexpected fixture path")
        replacement.replace(source)
        verify_private(w, exe, root/"profile")
        w.button(SELECTED, Access.BUTTON)
        until(lambda: any("压缩包已变化或无法确认版本" in n for n in controls(w)),
              "Stale selection was not rejected")
        for label in [COPIED, DOC, ALL, SELECTED, "解压此项", "禁止复制旧内容", "失效选区"]:
            w.absent(label)
        w.shot("01-refused")
        close(w, TEXT)
    require(digest(source) == expected, "The replacement ZIP changed")
    result.update(replacement=expected, refused=True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (multiline, edge, changed)}))
