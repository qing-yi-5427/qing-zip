"""Native extraction concurrency, targeting, retarget and close policy.

All inputs are newly created ordinary ZIP members. No installed association,
system clipboard, external editor or persistent profile is involved.
"""
from __future__ import annotations

import hashlib
import time
import zipfile

import win32con as wc

from workbench import Access, Window, launch, main, require, until
from workbench_windows import close, forward


def payload(label, i):
    return f"qing-zip {label} {i:05}\n".encode() * 8


def pack(root, name, count):
    path = root / (name + ".zip")
    with zipfile.ZipFile(path, "x", zipfile.ZIP_DEFLATED) as z:
        for i in range(count):
            z.writestr(f"{name}-{i:05}.txt", payload(name, i))
    return path, count, digest(path)


def running_pack(root, name, count, paced):
    # Give every interleaved UI action time to land on a throttled desktop.
    # This affects only the concurrency fixtures, never the app or an A/B run.
    return pack(root, name, paced if Window.functional_delay >= .1 else count)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def verify(fixture, *, published=True):
    path, n, original = fixture
    require(digest(path) == original, "Source archive changed")
    dest = path.with_suffix("")
    if not published:
        require(not dest.exists(), f"Unexpected output from {path.name}")
        return 0
    require(len(list(dest.iterdir())) == n, f"Unexpected entries for {path.name}")
    for i in range(n):
        require((dest / f"{path.stem}-{i:05}.txt").read_bytes() == payload(path.stem, i), "Wrong payload")
    return n


def check_partial(fixture, count):
    path, planned, original = fixture
    require(digest(path) == original, "Cancelled operation changed the input")
    remaining = sorted(path.with_suffix("").iterdir())
    require(0 < len(remaining) == count < planned, "Unexpected number of retained files")
    expected = {f"{path.stem}-{i:05}.txt": i for i in range(planned)}
    for item in remaining:
        require(item.name in expected and item.read_bytes() == payload(path.stem, expected[item.name]),
                "Unknown, incomplete or damaged retained file")
    return count


def retained_note(w, fixture):
    destination = fixture[0].with_suffix("")
    count = sum(1 for _ in destination.iterdir())
    require(0 < count < fixture[1], "Cancellation did not stop during publication")
    w.wait_for(f"已有 {count} 项保留在 {destination}。")
    return count


def active(w, fixture):
    w.button(fixture[0].name, Access.TAB)
    w.wait_for(f"{fixture[0].stem}-00000.txt", Access.ENTRY)


def submit(w, fixture):
    active(w, fixture)
    w.button("解压到", Access.BUTTON)
    w.button("解压", Access.BUTTON)
    w.absent("保存到")


def pair(w, a, b):
    w.wait_for(a[0].name, Access.TAB)
    w.wait_for(b[0].name, Access.TAB)
    submit(w, a)
    submit(w, b)
    w.wait_for("2 项任务运行中", Access.BUTTON)


def state(w, fixture, keyword):
    prefix = "智能解压  ·  " + fixture[0].name + "  ·  "
    until(lambda: any(i.name.startswith(prefix) and keyword in i.name for i in w.ax.snapshot()),
          prefix + keyword, timeout=90)


def detail_positions(w, *fixtures):
    return {f[0].name: list(w.wait_for("详情  ·  智能解压  ·  " + f[0].name, Access.BUTTON).rect)
            for f in fixtures}


def overlap(exe, root, out, result):
    a = running_pack(root, "春日影集", 33000, 52000)
    b = running_pack(root, "会议资料", 31000, 48000)
    c = pack(root, "对照", 2)
    with launch(exe, [a[0], b[0]], root/"profile", out, result) as w:
        w.functional_delay = 0
        pair(w, a, b)
        forward(w, root, [c[0].name])
        w.wait_for("对照-00000.txt", Access.ENTRY)
        w.wait_for(c[0].name, Access.TAB)
        w.wait_for("2 项任务运行中", Access.BUTTON)
        w.shot("01-listing", .01)
        w.button("解压到", Access.BUTTON)
        w.button("解压", Access.BUTTON)
        w.wait_for("已有两个任务运行，请等待完成后重试。")
        w.shot("01-third-refused", .01)
        w.key(wc.VK_ESCAPE)
        w.button("任务", Access.BUTTON)
        for fixture in (a, b):
            state(w, fixture, "已用")
        initial = detail_positions(w, a, b)
        w.shot("02-running", .01)
        for fixture in (a, b):
            state(w, fixture, "已完成")
        w.shot("03-finished")
        final = detail_positions(w, a, b)
        result["detail_positions"] = [initial, final]
        require(initial == final, "Task buttons moved as the jobs completed")
    result.update(verified=sum(verify(f) for f in (a, b)), third_refused=True,
                  listing_only=verify(c, published=False))


def cancel_one(exe, root, out, result):
    a = running_pack(root, "先启动", 8100, 98000)
    b = running_pack(root, "继续执行", 4700, 10000)
    with launch(exe, [a[0], b[0]], root/"profile", out, result) as w:
        # Each step below waits for its own tab, form, action or running
        # state. Race cancellation against publication, not a pacing sleep.
        w.functional_delay = 0
        pair(w, a, b)
        w.button("任务", Access.BUTTON)
        for fixture in (a, b):
            state(w, fixture, "已用")
        initial = detail_positions(w, a, b)
        w.shot("01-overlap", 0)
        w.button("取消  ·  智能解压  ·  " + a[0].name, Access.BUTTON)
        w.functional_delay = Window.functional_delay
        prefix = "智能解压  ·  " + a[0].name + "  ·  已取消"
        until(lambda: any(i.name == "检查输出目录" or i.name.startswith(prefix)
                          for i in w.ax.snapshot()), "No cancellation receipt", timeout=40)
        count = 0
        # A competing completion may have left this result in history.
        # Never infer a clean rollback from the absence of an auto-opened sheet.
        automatic = any(i.name == "检查输出目录" for i in w.ax.snapshot())
        result["automatic_review"] = automatic
        if not automatic and a[0].with_suffix("").exists():
            w.shot("01-history-receipt")
            w.button("详情  ·  智能解压  ·  " + a[0].name, Access.BUTTON)
            w.wait_for("检查输出目录", Access.BUTTON)
        if automatic or a[0].with_suffix("").exists():
            count = retained_note(w, a)
            w.absent("重试")
            w.shot("01-retained")
            w.key(wc.VK_ESCAPE)
        state(w, a, "已取消")
        state(w, b, "已完成")
        w.shot("02-history")
        final = detail_positions(w, a, b)
        result["detail_positions"] = [initial, final]
        require(initial == final, "Task buttons moved on cancellation")
    result.update(cancelled_outputs=check_partial(a, count) if count else verify(a, published=False),
                  planned=a[1], other_verified=verify(b))


def retained(exe, root, out, result):
    # The direct writer retains the latest 4096 rollback handles. Cancel
    # well after that window, then account for every surviving file.
    path, planned, original = pack(root, "保留核对", 20000)
    destination = path.with_suffix("")

    def published():
        if not destination.is_dir():
            return False
        seen = sum(1 for _ in destination.iterdir())
        if seen < 6500:
            return False
        result["visible_before_cancel"] = seen
        return True

    with launch(exe, [path], root/"profile", out, result) as w:
        submit(w, (path, planned, original))
        w.button("任务", Access.BUTTON)
        # With a single job the button needs no title suffix.
        cancel = "取消"
        w.wait_for(cancel, Access.BUTTON)
        until(published, "Expected published entries before cancelling", timeout=60)
        w.button(cancel, Access.BUTTON)
        w.wait_for("检查输出目录", Access.BUTTON)
        survivors = sorted(destination.iterdir())
        count = len(survivors)
        require(0 < count < planned, "Cancellation did not stop in the publication window")
        names = [i.name for i in w.ax.snapshot()]
        message = f"已有 {count} 项保留在 {destination}。"
        require(names.count(message) == 1 and not any("个解压完成并通过" in n for n in names),
                "Missing, duplicated or inaccurate retained-output receipt")
        require("重试" not in names and "打开新包" not in names, "Offered unsafe retry")
        w.shot("01-retained")
        w.button("技术信息")
        full = f"已保留 {count} 个解压完成并通过完整性检查的文件"
        until(lambda: any(full in i.name and str(destination) in i.name for i in w.ax.snapshot()),
              "Missing original publication diagnostic")
        w.shot("02-diagnostic")
        w.key(wc.VK_ESCAPE)
        state(w, (path, planned, original), "已取消")
        w.shot("03-history")
    require(digest(path) == original and survivors == sorted(destination.iterdir()),
            "Cancellation changed the original or closing changed retained files")
    check_partial((path, planned, original), count)
    result.update(retained=count, planned=planned, original=original, verified=count)


def retarget(exe, root, out, result):
    a, b = running_pack(root, "busy", 8400, 19000), pack(root, "small", 2)
    with launch(exe, [a[0], b[0]], root/"profile", out, result) as w:
        w.wait_for(b[0].name, Access.TAB)
        submit(w, a)
        active(w, b)
        w.button("解压到", Access.BUTTON)
        require(w.wait_for("保存到", Access.EDIT).focus, "Destination lost focus")
        w.input.text(str(root/"busy"))
        w.button("解压", Access.BUTTON)
        w.wait_for("解压路径与运行中的任务重叠，请选择其他输出目录或等当前解压完成。")
        w.shot("01-preserved")
        w.button("保存到", Access.EDIT)
        w.key(wc.VK_END)
        for _ in range(len("\\busy")):
            w.input.key(wc.VK_BACK)
        time.sleep(.1)
        w.button("解压", Access.BUTTON)
        w.absent("保存到")
        w.button("任务", Access.BUTTON)
        for f in (a, b):
            state(w, f, "已完成")
        require(not any("失败" in i.name for i in w.ax.snapshot()), "Rejected draft became a failed job")
        w.shot("02-retried")
    result.update(verified=verify(a)+verify(b), changed_destination=True)


def same_name(exe, root, out, result):
    fixtures = {}
    for team, count in (("上海", 36000), ("北京", 27000)):
        folder = root / team / "资料"
        folder.mkdir(parents=True)
        fixtures[team] = pack(folder, "会议纪要", count)
    labels = {}
    with launch(exe, [v[0] for v in fixtures.values()], root/"profile", out, result) as w:
        w.functional_delay = 0
        for team, (path, _, _) in fixtures.items():
            hint = str(path.parent.relative_to(root))
            labels[team] = f"智能解压  ·  {hint}  ›  {path.name}"
            w.button(f"{path.name}  ·  {hint}", Access.TAB)
            w.wait_for("会议纪要-00000.txt", Access.ENTRY)
            w.button("解压到", Access.BUTTON)
            w.button("解压", Access.BUTTON)
            w.absent("保存到")
        w.wait_for("2 项任务运行中", Access.BUTTON)
        w.button("任务", Access.BUTTON)
        for label in labels.values():
            w.wait_for("取消  ·  " + label, Access.BUTTON)
        w.shot("01-live", .01)
        for team, label in labels.items():
            until(lambda: any(i.name.startswith(label + "  ·  已完成") for i in w.ax.snapshot()),
                  "Missing distinct completion for " + team, timeout=90)
            w.button("详情  ·  " + label, Access.BUTTON)
            w.wait_for("路径  " + str(fixtures[team][0]))
            w.shot("02-" + team)
            w.key(wc.VK_ESCAPE)
    result.update(labels=labels, verified={name: verify(f) for name, f in fixtures.items()})


def close_busy(exe, root, out, result):
    a = pack(root, "退出复核", 90000)
    with launch(exe, [a[0]], root/"profile", out, result, accept_exit=True) as w:
        w.functional_delay = 0
        submit(w, a)
        close(w.app, w.hwnd)
        w.wait_for("取消任务并退出", Access.BUTTON)
        w.shot("01-confirm", .03)
        w.button("继续运行", Access.BUTTON)
        w.wait_for("解压到", Access.BUTTON)
        close(w.app, w.hwnd)
        w.button("取消任务并退出", Access.BUTTON)
        until(lambda: not w.app.alive(), "Application did not drain before exit", timeout=40)
    result.update(cancelled_outputs=verify(a, published=False))


def close_after_output(exe, root, out, result, back):
    fixture = pack(root, "退出保留", 35000)
    destination = fixture[0].with_suffix("")
    with launch(exe, [fixture[0]], root/"profile", out, result, accept_exit=True) as w:
        w.functional_delay = 0
        submit(w, fixture)
        close(w.app, w.hwnd)
        w.wait_for("取消任务并退出", Access.BUTTON)
        until(lambda: destination.is_dir() and sum(1 for _ in destination.iterdir()) >= 6500,
              "Publication did not reach the retention window", timeout=60)
        w.button("取消任务并退出", Access.BUTTON)
        w.wait_for("确认退出", Access.BUTTON)
        count = retained_note(w, fixture)
        w.shot("01-confirm-output")
        if back:
            w.button("返回", Access.BUTTON)
            w.button("任务", Access.BUTTON)
            state(w, fixture, "已取消")
            w.button("详情", Access.BUTTON)
            require(retained_note(w, fixture) == count, "History does not match the exit prompt")
            w.shot("02-reopened")
            w.key(wc.VK_ESCAPE)
            close(w.app, w.hwnd)
        else:
            w.button("确认退出", Access.BUTTON)
        until(lambda: not w.app.alive(), "Application did not exit after review", timeout=40)
    result.update(verified=check_partial(fixture, count), returned=back)


def exit_retained(exe, root, out, result):
    close_after_output(exe, root, out, result, False)


def exit_return(exe, root, out, result):
    close_after_output(exe, root, out, result, True)


if __name__ == "__main__":
    raise SystemExit(main({f.__name__: f for f in (overlap, cancel_one, retained, retarget, close_busy,
                                                     exit_retained, exit_return, same_name)}))
