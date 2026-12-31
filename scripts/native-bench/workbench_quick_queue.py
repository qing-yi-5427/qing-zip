"""Isolated keep-original requests share one compact GPUI window.

Only synthetic ordinary archives on our private desktop. The receiver must
keep the waiting password sheet, deduplicate repeated paths and decline
stale exit confirmation. Capture no populated credential control.
"""
from functools import partial
import json
import os
import time

import win32con as wc
import win32gui

from host import private_app
from workbench import Access, ROOT, TEXT, Window, archive, main, require, until
from workbench_compact_sizes import resize
from workbench_quick_handoff import KEEP, another, cancel, fixtures, pending, proof, reach
from workbench_vault import checked, protected, type_known


def send(w, sample, out, result):
    with another(w, sample, out, result) as other:
        require(other is None, "Expected handoff instead of a second window")
    w.app.check(w.hwnd)
    require(w.app.windows() == [w.hwnd], "Primary lost ownership")
    require(not list(sample.parent.rglob("*.txt")), "Waiting item was released too early")


def resize_prompt(w, result):
    """Capture only the empty, focused editor. The footer is fixed."""
    def visible():
        items = {i.name: i for i in w.ax.snapshot()
                 if i.name in ("密码", "继续或重新保存", "关闭对话框")}
        if len(items) != 3 or not items["密码"].focus:
            return None
        field = items["密码"].rect
        header = items["关闭对话框"].rect
        footer = items["继续或重新保存"].rect
        scale = w.input.scale
        if (field[1] >= header[3] + 15 * scale and field[3] <= footer[1] - 14 * scale
                and 0 <= field[0] < field[2] <= 480 * scale):
            return field

    result["prompt_views"] = []
    for height in (440, 332, 260, 236):
        resize(w, (480, height))
        until(visible, "Focused password editor hidden by the heading or footer", timeout=4)
        w.shot(f"02-empty-{height}")
        result["prompt_views"].append([height, visible()])
    w.wheel(-8, x=64, y=138)
    time.sleep(.35)
    require(not visible(), "Manual scroll snapped back to the password editor")
    resize(w, (480, 332))
    until(visible, "Password editor not restored on resize")
    result["manual_scroll"] = True


def exercise(case, exe, root, out, result):
    require(root.name.startswith("qing-native-") and not any(root.iterdir())
            and root.resolve(strict=True) == root
            and root.is_relative_to((ROOT / "evidence").resolve()),
            "Expected a fresh disposable directory")
    samples, profile, a, b, original, known, before, primary = fixtures(exe, root, result)
    sources = [a, b, original]
    if case == "names":
        east, north = (samples / team / "收件箱" / "B.zip" for team in ("上海", "北京"))
        for target in (east, north):
            target.parent.mkdir(parents=True)
        b.rename(east)
        north.write_bytes(archive({"wrong.txt": b"not requested"}))
        b = east
        sources = [a, b, north, original]
        before = {p.relative_to(root).as_posix(): proof(p) for p in sources}
        result["before"] = before
    if case == "encodings":
        from workbench_quick_names import CASES, member
        c = samples / "C.zip"
        sources.append(c)
        legacy = {}
        for path, (encoding, name) in zip((b, c), CASES[1:3]):
            path.write_bytes(member(encoding, name, False))
            before[path.name] = proof(path)
            legacy[name] = encoding.encode("ascii")
        require(len(legacy) == 2, "Need two distinct legacy name fixtures")
    with private_app(exe, [KEEP, a], profile, primary) as app:
        w = Window(app, out, primary)
        until(lambda: pending(w) == "继续深度解压", "First archive did not pause")
        require(w.wait_for("密码", Access.EDIT).focus, "Password did not acquire focus")
        w.shot("01-first")
        send(w, b, out, result)
        w.wait_for("等待 1 项")
        send(w, a, out, result)
        send(w, b, out, result)
        w.wait_for("等待 1 项")
        require(w.wait_for("密码", Access.EDIT).focus, "Handoff moved input focus")
        w.shot("02-queued")
        require(not list(samples.rglob("private.txt")), "Unexpected private output")
        if case == "encodings":
            send(w, c, out, result)
            w.wait_for("等待 2 项")
            require(w.wait_for("密码", Access.EDIT).focus, "Second handoff moved input focus")
            type_known(w, "密码", known)
            w.button("继续或重新保存", Access.BUTTON)
            until(lambda: len(list(samples.rglob("*.txt"))) == 3, "Queued ZIPs did not run")
            w.wait_for("查看结果", Access.BUTTON)
            w.absent("密码")
            w.shot("03-complete")
            result["manual_password_submissions"] = 1
            expected = {"private.txt": TEXT, **legacy}
        elif case == "names":
            send(w, north, out, result)
            w.wait_for("等待 2 项")
            w.key(wc.VK_ESCAPE)
            w.wait_for("队列已暂停  ·  等待 2 项")
            w.button("管理队列", Access.BUTTON)
            w.wait_for(f"移出 1 · B.zip  —  {east}")
            target = f"移出 2 · B.zip  —  {north}"
            w.wait_for(target)
            w.shot("03-same-parent")
            w.button(target)
            w.wait_for("队列已暂停  ·  等待 1 项")
            w.button("处理会话", Access.BUTTON)
            w.wait_for("继续深度解压")
            type_known(w, "密码", known)
            w.button("继续或重新保存", Access.BUTTON)
            until(lambda: any(east.parent.rglob("plain.txt")), "Remaining item did not run")
            w.wait_for("查看结果", Access.BUTTON)
            w.absent("密码")
            w.shot("04-complete")
            result["manual_password_submissions"] = 1
            expected = {"private.txt": TEXT, "plain.txt": TEXT}
        elif case == "stale":
            # Hold the old object under another name, and put an exact copy at
            # the path. Size, timestamps and content are deliberately equal.
            previous = samples / "previous.zip"
            stamp = b.stat().st_mtime_ns
            b.rename(previous)
            with b.open("xb") as stream:
                stream.write(previous.read_bytes())
            os.utime(b, ns=(b.stat().st_atime_ns, stamp))
            sources.append(previous)
            current = {p.name: proof(p) for p in sources}
            require(current[previous.name] == before[b.name] and
                    current[b.name][1] != before[b.name][1] and
                    current[b.name][2:] == before[b.name][2:], "Invalid replacement fixture")
            before = current
            result["replacement"] = current[b.name]
            type_known(w, "密码", known)
            w.button("继续或重新保存", Access.BUTTON)
            until(lambda: any(samples.rglob("plain.txt")) or
                  any("已变化" in i.name or "已更改" in i.name for i in w.ax.snapshot()),
                  "No terminal output or failure notice", timeout=50)
            result["replacement_extracted"] = any(samples.rglob("plain.txt"))
            require(not result["replacement_extracted"], "Queued replacement was extracted")
            result["revision_warning"] = any("压缩包已变化" in i.name for i in w.ax.snapshot())
            require(result["revision_warning"], "Missing revision warning")
            # A pending session can offer an empty password field for every
            # failure reason. End it without retrying or capturing the editor.
            result["expired_sheet"] = any(i.name == "结束会话…" for i in w.ax.snapshot())
            result["session_pending"] = pending(w) == "继续深度解压"
            if result["expired_sheet"]:
                w.absent("密码")
                w.absent("继续或重新保存")
                w.absent("跳过选中项")
                w.shot("03-expired")
                w.button("结束会话…", Access.BUTTON)
                w.wait_for("结束深度解压")
                w.button("结束会话", Access.BUTTON)
                w.wait_for("会话已结束；原压缩包和恢复目录已保留。")
            elif result["session_pending"]:
                reach(w, "结束会话", Access.BUTTON)
                w.wait_for("结束深度解压")
                w.button("结束会话", Access.BUTTON)
                w.wait_for("会话已结束；原压缩包和恢复目录已保留。")
            w.absent("密码")
            w.shot("03-replaced")
            expected = {"private.txt": TEXT}
        elif case == "resume":
            resize_prompt(w, result)
            type_known(w, "密码", known)
            w.button("继续或重新保存", Access.BUTTON)
            until(lambda: len(list(samples.rglob("plain.txt"))) == 1, "Waiting ZIP did not run")
            w.wait_for("查看结果", Access.BUTTON)
            w.absent("密码")
            w.shot("03-complete")
            result["manual_password_submissions"] = 1
            expected = {"private.txt": TEXT, "plain.txt": TEXT}
        else:
            w.key(wc.VK_ESCAPE)
            w.wait_for("队列已暂停  ·  等待 1 项")
            w.wait_for("处理会话", Access.BUTTON)
            w.shot("03-paused")
            if case in ("exit_changed", "menu_changed"):
                c = samples / "C.zip"
                c.write_bytes(archive({"later.txt": b"third"}))
                sources.append(c)
                before[c.name] = proof(c)
                app.check(w.hwnd)
                if case == "menu_changed":
                    w.button("管理队列", Access.BUTTON)
                    target = f"移出 1 · {b.name}  —  {b}"
                    w.wait_for(target)
                    send(w, c, out, result)
                    # The open menu owns the accessible view until activation.
                    w.button(target)
                    w.wait_for("队列已更新，未移出任何等待项。")
                    w.wait_for("队列已暂停  ·  等待 2 项")
                    result["later_delivery_retained"] = True
                else:
                    win32gui.PostMessage(w.hwnd, wc.WM_CLOSE, 0, 0)
                    w.wait_for("解压队列尚未完成")
                    send(w, c, out, result)
                    w.wait_for("等待 2 项")
                    w.button("清空等待项并退出", Access.BUTTON)
                    w.wait_for("刚收到新的解压请求。请核对更新后的队列，再确认是否退出。")
                    w.wait_for("还有 2 个压缩包尚未处理。退出后将清空等待项，原包保留。")
                    w.shot("04-recheck")
                    w.key(wc.VK_ESCAPE)
                    w.wait_for("队列已暂停  ·  等待 2 项")
                    result["later_delivery_retained"] = True
            w.button("管理队列", Access.BUTTON)
            if case in ("exit_changed", "menu_changed"):
                w.button("清空等待项")
            else:
                w.button(f"移出 1 · {b.name}  —  {b}")
            w.absent("管理队列")
            w.button("处理会话", Access.BUTTON)
            w.wait_for("继续深度解压")
            cancel(w, "05-cancelled")
            expected = {}
    checked(profile, known, False)
    after = {(p.relative_to(root).as_posix() if case == "names" else p.name): proof(p)
             for p in sources}
    require(before == after, "An original was changed")
    files = [p for p in samples.rglob("*") if p.is_file() and p not in sources]
    require(len(files) == len(expected) and {p.name: p.read_bytes() for p in files} == expected,
            "Wrong file count, names or bytes")
    require(known not in json.dumps(result), "Unexpected credential in receipt")
    clients = result["runs"][1:]
    require(all(not c["window_created"] and c["exit"] == 0 for c in clients),
            "One or more launches failed to join the compact window")
    result.update(exact_outputs=len(expected), no_secondary_windows=True, handoffs=len(clients),
                  originals_intact=True, password_persisted=False)


if __name__ == "__main__":
    raise SystemExit(main({k: protected(partial(exercise, k))
                           for k in ("resume", "clear", "exit_changed", "menu_changed", "encodings", "stale", "names")}))
