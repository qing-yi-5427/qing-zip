"""Exercise native batch handling against ordinary files on a private desktop.

No installed profile, Explorer, clipboard, file associations, links, alternate
streams, transactions or Recycle Bin. Every input is generated in the scenario.
"""
from __future__ import annotations

from contextlib import contextmanager
import hashlib
import time

import win32con as wc
import win32gui

from inputs import WindowInput
from workbench import Access, Window, archive, launch, main, require, same_tree, until


class Batch(Window):
    """Bind a second HWND to the same private job and audit trail."""

    def __init__(self, workspace):
        self.app = workspace.app
        self.hwnd = self.app.hwnd(predicate=lambda h: h != workspace.hwnd
                                  and "批量处理" in win32gui.GetWindowText(h))
        self.input = WindowInput(self.app, self.hwnd)
        self.ax = Access(self.app, self.hwnd)
        self.out = workspace.out
        self.record = workspace.record
        self.record.setdefault("batch", []).append(self.app.info(self.hwnd))

    def rows(self):
        return [entry.name for entry in self.ax.snapshot() if entry.role == Access.ENTRY]

    def add(self, path):
        require(path.is_absolute(), "Use only absolute input paths")
        self.button("输入路径  Ctrl+L")
        self.wait_for("输入压缩包的完整路径", Access.EDIT)
        self.input.text(str(path))
        self.submit()
        until(lambda: any(str(path) in row for row in self.rows()), "Input did not appear", 3)

    def field(self, name, value, erase=0):
        self.button(name, Access.EDIT)
        if erase:
            self.input.key(wc.VK_END)
            for _ in range(erase):
                self.input.key(wc.VK_BACK)
        self.input.text(str(value))
        time.sleep(.10)

    def close(self):
        self.app.check(self.hwnd)
        win32gui.PostMessage(self.hwnd, wc.WM_CLOSE, 0, 0)
        until(lambda: self.hwnd not in self.app.windows(), "Batch window did not close", 4)


@contextmanager
def batch(w, label="批量处理"):
    w.button(label)
    b = Batch(w)
    try:
        yield b
    except Exception:
        if b.app.alive() and b.hwnd in b.app.windows():
            b.shot("failure-batch")
            w.record["batch_last_controls"] = [i.name for i in b.ax.snapshot()][:50]
        raise
    else:
        b.close()


def generate(root, count=2):
    paths = [root/f"{name}.zip" for name in ("alpha", "beta", "gamma", "delta")[:count]]
    originals = {}
    for i, path in enumerate(paths):
        data = archive({f"{path.stem}.txt": bytes([65 + i]) * (30 + i)})
        path.write_bytes(data)
        originals[path] = data
    return originals


def unchanged(result, originals):
    require(all(p.read_bytes() == data for p, data in originals.items()), "Archive source changed")
    result.update(original_sha256={p.name: hashlib.sha256(data).hexdigest()
                                  for p, data in originals.items()}, originals_preserved=True)


def integrity(exe, root, out, result):
    originals = generate(root)
    first, second = originals
    second.write_bytes(b"not an archive")
    with launch(exe, [], root/"profile", out, result) as w, batch(w) as b:
        b.add(first)
        b.add(first)
        require(len(b.rows()) == 1, "Repeated input was added twice")
        b.add(second)
        b.key(wc.VK_DELETE)
        require(len(b.rows()) == 1, "Delete must remove one input")
        b.add(second)
        b.shot("01-two-sources")
        b.button("开始检查")
        b.wait_for("重试失败项")
        require(any("已完成" in r and str(first) in r for r in b.rows()), "Missing first result")
        require(any("失败" in r and str(second) in r for r in b.rows()), "Missing failure row")
        b.shot("02-one-failure")
        second.write_bytes(originals[second])
        b.button("重试失败项")
        b.wait_for("开始重试")
        require(sum("待处理" in r for r in b.rows()) == 1, "Retry included the completed item")
        b.shot("03-retry-selected")
        b.button("开始重试")
        b.wait_for("新批次")
        require(len(b.rows()) == 2 and all("已完成" in r for r in b.rows()), "Retry mismatch")
        b.shot("04-both-verified")
    require(not (root/"profile/local/qing-zip/BatchResume/pending.json").exists(),
            "Verification created a persistent extraction queue")
    unchanged(result, originals)
    result.update(checks=2, retried_failed_only=True, duplicate_ignored=True)


def conflict(exe, root, out, result):
    originals = generate(root)
    existing = root/"1-alpha/alpha.txt"
    late = root/"2-beta/beta.txt"
    existing.parent.mkdir()
    late.parent.mkdir()
    existing.write_bytes(b"original")
    with launch(exe, [], root/"profile", out, result) as w, batch(w) as b:
        for path in originals:
            b.add(path)
        b.button("批量解压")
        b.button("确认替换")
        b.shot("01-targets")
        b.button("开始解压")
        b.wait_for("替换 1 个文件")
        require(any(str(existing) in r for r in b.rows()), "Wrong replacement target")
        b.shot("02-review")
        b.button("取消")
        require(existing.read_bytes() == b"original" and not late.exists(), "Cancellation wrote output")
        b.button("开始解压")
        b.wait_for("替换 1 个文件")
        late.write_bytes(b"arrived after review")
        b.button("替换 1 个文件")
        b.wait_for("重新核对")
        require(existing.read_bytes() == b"A"*30, "Confirmed replacement was not applied")
        require(late.read_bytes() == b"arrived after review", "Late arrival was silently replaced")
        b.shot("03-late-arrival")
        b.button("重新核对")
        b.button("开始重试")
        b.wait_for("替换 1 个文件")
        require(any(str(late) in r for r in b.rows()), "Retry used stale conflicts")
        b.shot("04-new-conflict")
        b.button("替换 1 个文件")
        b.wait_for("新批次")
        b.shot("05-complete")
    same_tree(existing.parent, {"alpha.txt": b"A"*30})
    same_tree(late.parent, {"beta.txt": b"B"*31})
    unchanged(result, originals)
    result.update(cancel_preserved=True, late_arrival_reviewed=True, replacements=2)


def skipped(exe, root, out, result):
    source = root/"set.zip"
    payload = archive({"conflict.txt": b"new", "written.txt": b"write once"})
    source.write_bytes(payload)
    saved = root/"set"
    saved.mkdir()
    old = saved/"conflict.txt"
    old.write_bytes(b"existing")
    with launch(exe, [], root/"profile", out, result) as w, batch(w) as b:
        b.add(source)
        b.button("智能解压")
        b.button("跳过")
        b.button("开始解压")
        b.wait_for("重试跳过项")
        b.shot("01-partial")
        same_tree(saved, {"conflict.txt": b"existing", "written.txt": b"write once"})
        b.button("重试跳过项")
        b.wait_for("开始重试")
        b.shot("02-rename-only")
        b.button("开始重试")
        b.wait_for("新批次")
        b.shot("03-success")
    content = {p.name: p.read_bytes() for p in saved.iterdir() if p.is_file()}
    require(len(content) == 3 and sorted(content.values()) == [b"existing", b"new", b"write once"],
            "Member retry created more than one file or lost an original")
    require(old.read_bytes() == b"existing", "Existing conflict changed")
    unchanged(result, {source: payload})
    result.update(files=sorted(content), skipped_only=True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (integrity, conflict, skipped)}))
