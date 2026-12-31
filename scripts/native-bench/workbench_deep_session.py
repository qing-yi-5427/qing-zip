"""Single deep sessions in a fresh private profile, regular ZIPs only."""
from __future__ import annotations

from functools import partial
import hashlib
import json
import time

import win32con as wc

from host import environment
from workbench import Access, archive, launch, main, require, until


def reach(w, name, role=None):
    # Compact progress windows have a scrollable form with a fixed footer.
    for _ in range(16):
        height = w.app.info(w.hwnd)["client"][3]
        items = [i for i in w.ax.snapshot()
                 if i.name == name and (role is None or i.role == role)]
        require(len(items) <= 1, f"Ambiguous {name}")
        if items:
            _, top, _, bottom = items[0].rect
            if top > 98*w.input.scale and bottom < height-64*w.input.scale:
                w.button(name, role)
                return
            if top < 98*w.input.scale:
                w.wheel(-1, x=25, y=210)
                continue
        w.wheel(1, x=25, y=210)
    raise TimeoutError(f"Could not scroll to {name}")


def adjust(w, depth):
    w.wait_for("继续深度解压")
    w.wait_for("同名文件 自动改名")
    w.absent("打开结果位置")
    reach(w, "调整解压限制")
    w.wait_for("解码量 GiB", Access.EDIT)
    w.wait_for("预留空间 GiB", Access.EDIT)
    require(not any(i.role == Access.EDIT and i.name == "恢复目录" for i in w.ax.snapshot()),
            "A running session cannot move its recovery directory")
    reach(w, "最大深度", Access.EDIT)
    w.input.key(wc.VK_END)
    for _ in range(3):
        w.input.key(wc.VK_BACK)
    w.input.text(str(depth))
    time.sleep(.12)
    w.shot(f"0{depth}-limits")
    w.button("继续或重新保存", Access.BUTTON)


def limits(exe, root, out, result):
    profile = root/"profile"
    environment(profile.resolve(), False, {})
    prefs = profile/"local/qing-zip/native/settings-v1.json"
    prefs.parent.mkdir(parents=True)
    # The verified payload alone is larger than one MiB. Truncating the
    # configured byte limit to whole MiB would pause the last member.
    budget = (1 << 20) + 65535
    options = dict(depth=1, bytes=budget, reserve_bytes=(1 << 30)+17)
    prefs.write_text(json.dumps(dict(schema=1, preferences=dict(
        deepLimits=options, overwrite="rename"))), encoding="utf8")
    source = root/"nested.zip"
    payload = b"three-level ordinary input" * 42000
    inner = archive({"final.txt": payload})
    middle = archive({"third.zip": inner})
    original = archive({"second.zip": middle})
    require((1 << 20) < len(payload) < len(payload)+len(inner)+len(middle) <= budget,
            "Fixture no longer distinguishes fractional and rounded limits")
    with source.open("xb") as f:
        f.write(original)
    before = source.stat()
    with launch(exe, ["--quick-extract-keep", source], profile, out, result) as w:
        w.wait_for("待处理  second.zip")
        w.shot("01-pending")
        w.button("继续或重新保存", Access.BUTTON)
        w.wait_for("返回待处理会话", Access.BUTTON)
        w.absent("重试")
        w.shot("01-rejected")
        reach(w, "返回待处理会话", Access.BUTTON)
        w.wait_for("待处理  second.zip")
        adjust(w, 2)
        w.wait_for("待处理  third.zip")
        adjust(w, 3)
        w.wait_for("查看结果", Access.BUTTON)
        w.shot("04-complete")
        w.absent("处理会话")
        until(lambda: (root/"nested/final.txt").is_file(), "Missing published payload")
    after = source.stat()
    require(before.st_ino == after.st_ino and before.st_mtime_ns == after.st_mtime_ns
            and source.read_bytes() == original, "Original archive changed")
    files = {p.relative_to(root/"nested").as_posix(): p.read_bytes()
             for p in (root/"nested").rglob("*") if p.is_file()}
    require(files == {"final.txt": payload}, "Unexpected published contents")
    result.update(depths=[1, 2, 3], byte_limit=budget, decoded=len(payload)+len(inner)+len(middle),
                  rejected_resume_recovered=True, original=hashlib.sha256(original).hexdigest(),
                  verified=hashlib.sha256(payload).hexdigest())


def queued(end, exe, root, out, result):
    """A rejected resume must keep the same live node and the remaining queue."""
    from creation_controls import seed
    from workbench_intake import proof

    profile, inputs, staged = root/"profile", root/"inputs", root/"staged"
    inputs.mkdir()
    staged.mkdir()
    seed(profile, sameFolder=True, deepExtract=True, overwrite="rename", reduceMotion=True,
         openAfter=False, closeAfter=False, deepLimits=dict(depth=1, recovery_directory=str(staged)))
    source, removed, later = [inputs/name for name in ("nested.zip", "drop.zip", "later.zip")]
    inner = archive({"final.txt": b"first"})
    source.write_bytes(archive({"second.zip": archive({"third.zip": inner})}))
    removed.write_bytes(archive({"removed.txt": b"never"}))
    later.write_bytes(archive({"later.txt": b"last"}))
    before = {p: proof(p) for p in (source, removed, later)}
    expected = {"later/later.txt": b"last"}
    if not end:
        expected["nested/final.txt"] = b"first"

    def check():
        require(all(proof(p) == mark for p, mark in before.items()), "Archive changed")
        require(not list(inputs.rglob("*.txt")), "Early publication")

    with launch(exe, ["--quick-extract-keep", source, removed, later], profile, out, result) as w:
        for step, name in [(2, "second.zip"), (3, "third.zip")]:
            w.wait_for("待处理  " + name)
            check()
            w.button("继续或重新保存", Access.BUTTON)
            w.wait_for("返回待处理会话", Access.BUTTON)
            w.shot(f"rejected-{step}")
            check()
            reach(w, "返回待处理会话", Access.BUTTON)
            w.wait_for("待处理  " + name)
            if step == 2:
                w.key(wc.VK_ESCAPE)
                w.wait_for("返回待处理会话", Access.BUTTON)
                w.key(wc.VK_ESCAPE)
                w.wait_for("队列已暂停  ·  等待 2 项")
                w.button("管理队列", Access.BUTTON)
                w.button(f"移出 1 · {removed.name}  —  {removed}")
                w.wait_for("队列已暂停  ·  等待 1 项")
                w.button("继续会话", Access.BUTTON)
                w.wait_for("待处理  " + name)
            elif end:
                reach(w, "结束会话", Access.BUTTON)
                w.wait_for("结束深度解压")
                w.button("结束会话", Access.BUTTON)
                w.wait_for("会话已结束；原压缩包和恢复目录已保留。")
                w.shot("ended")
                check()
                w.key(wc.VK_ESCAPE)
                w.wait_for("继续队列", Access.BUTTON)
                check()
                w.button("继续队列", Access.BUTTON)
                break
            adjust(w, step)
        until(lambda: len(list(inputs.rglob("*.txt"))) == len(expected), "Queue did not continue", 15)
        w.wait_for("查看结果", Access.BUTTON)
        w.shot("completed")
    files = {p.relative_to(inputs).as_posix(): p.read_bytes() for p in inputs.rglob("*")
             if p.is_file() and p not in before}
    require(files == expected, f"Unexpected output {list(files)}")
    require(all(proof(p) == mark for p, mark in before.items()), "Archive changed")
    require(len(list(staged.glob("deep-*"))) == int(end), "Unexpected recovery folder count")
    if end:
        paths = list(staged.rglob("third.zip"))
        require(len(paths) == 1 and paths[0].read_bytes() == inner, "Pending archive changed")
    result.update(rejections=2, outputs=list(files), originals=3, removed=1, ended=end)


if __name__ == "__main__":
    raise SystemExit(main({"limits": limits, "queue_resume": partial(queued, False),
                           "queue_end": partial(queued, True)}))
