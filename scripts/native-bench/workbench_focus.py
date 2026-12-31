"""Keyboard regression checks for isolated qing-zip windows and generated ZIPs.

Only owned HWNDs receive local messages. Posted Unicode characters are not a
physical IME session. The only destructive action removes a disposable ZIP
member, never an archive or a file on the host desktop.
"""
from __future__ import annotations

import hashlib
import time

import win32api
import win32con as wc
import win32gui

from workbench import Access, cached_observation, archive, launch, main, require, same_archive, until

SMART = "智能创建同名目录"
CONFIRM = "确认删除"
CLOSE = "关闭对话框"


def message(w, key, phase):
    w.app.check(w.hwnd)
    flags = {"press": 0, "held": 1 << 30, "release": 3 << 30}[phase]
    param = 1 | win32api.MapVirtualKey(key, 0) << 16 | flags
    code = wc.WM_KEYUP if phase == "release" else wc.WM_KEYDOWN
    win32gui.PostMessage(w.hwnd, code, key, param)
    w.record["actions"].append([phase, key])
    time.sleep(.35)


def focus(w):
    return [item.name for item in w.ax.snapshot() if item.focus]


@cached_observation
def checked(w):
    ax = w.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    query = ax.client.CreateCacheRequest()
    prop = getattr(api, "UIA_ToggleToggleStatePropertyId", 30086)
    checkbox_role = getattr(api, "UIA_CheckBoxControlTypeId", 50002)
    for key in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId,
                api.UIA_ControlTypePropertyId, prop):
        query.AddProperty(key)
    nodes = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    found = []
    for i in range(nodes.Length):
        node = nodes.GetElement(i)
        if (node.CachedProcessId == ax.app.pid and node.CachedName == SMART
                and node.CachedControlType == checkbox_role):
            found.append(node.GetCachedPropertyValue(prop))
    require(found in ([0], [1]), f"Missing or ambiguous checkbox state {found}")
    return int(found[0])


def sample(root):
    path = root/"fixture.zip"
    contents = {"example.txt": b"fixture data", "keep.txt": b"preserve this"}
    original = archive(contents)
    with path.open("xb") as output:
        output.write(original)
    return path, contents, original


def checkbox(exe, root, out, result):
    path, _, original = sample(root)
    records = result["states"] = []
    with launch(exe, [path], root/"profile", out, result) as w:
        w.wait_for("example.txt", Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        w.wait_for("保存到", Access.EDIT)
        initial = checked(w)
        w.button(SMART)
        until(lambda: checked(w) == 1-initial, "Mouse click did not change the checkbox once")
        w.shot("01-click")
        for step, key in enumerate([wc.VK_SPACE, wc.VK_RETURN], 2):
            state = {"vk": key, "before": checked(w), "focus": focus(w)}
            records.append(state)
            for phase in ["press", "held", "release"]:
                message(w, key, phase)
                if phase == "press":
                    until(lambda: checked(w) != state["before"], "Press did not toggle", 2)
                state[phase] = checked(w)
                if phase != "held":
                    w.shot(f"{step:02d}-{phase}", .04)
            require(state["press"] != state["before"], "Key-down did not reach the checkbox")
        w.key(wc.VK_ESCAPE)
        w.absent(SMART)
        w.wait_for("example.txt", Access.ENTRY)
    require(path.read_bytes() == original, "Cancelling the options modified the input ZIP")
    require(not (root/"fixture").exists(), "Options unexpectedly produced an output")
    result["original"] = hashlib.sha256(original).hexdigest()
    for row in records:
        require(row["focus"] == [SMART], f"Checkbox missing AX focus: {row}")
        require(row["press"] == row["held"] == row["release"],
                f"A single key changed the checkbox more than once: {row}")


def review(w, path):
    before = path.read_bytes()
    w.button("example.txt", Access.ENTRY)
    w.key(wc.VK_DELETE)
    w.wait_for(CONFIRM, Access.BUTTON)
    w.key(wc.VK_RETURN)
    w.wait_for(CONFIRM, Access.BUTTON)
    require(path.read_bytes() == before, "Unfocused Enter reached the destructive command")


def returned(w, result):
    until(lambda: focus(w) == ["example.txt"], "Previous list cursor did not regain focus")
    w.key(wc.VK_DOWN)
    until(lambda: focus(w) == ["keep.txt"], "List did not receive the next keyboard command")
    result.update(returned_to_selection=True, list_navigation=True)


def tabs(exe, root, out, result):
    path, _, original = sample(root)
    with launch(exe, [path], root/"profile", out, result) as w:
        review(w, path)
        sequence = result["focus"] = []
        for index, target in enumerate([CLOSE, "取消", CONFIRM, CLOSE]):
            w.key(wc.VK_TAB)
            until(lambda: focus(w) == [target], f"Missing Tab target {target}", 2)
            sequence.append(focus(w))
            w.shot(f"0{index+1}-tab")
        w.key(wc.VK_ESCAPE)
        w.absent(CONFIRM)
        returned(w, result)
    require(path.read_bytes() == original, "Reviewing the selection changed the archive")
    result["original"] = hashlib.sha256(original).hexdigest()
    require(sequence == [[CLOSE], ["取消"], [CONFIRM], [CLOSE]],
            f"Tab focus escaped the modal or AX did not track it: {sequence}")


def fields(exe, root, out, result):
    path, _, original = sample(root)
    label = "包内完整名称"
    with launch(exe, [path], root/"profile", out, result) as w:
        w.button("example.txt", Access.ENTRY)
        w.key(wc.VK_F2)
        require(w.wait_for(label, Access.EDIT).focus, "Rename field has no initial focus")
        w.shot("00-initial")
        sequence = result["focus"] = []
        for index, target in enumerate(["取消", "保存名称", CLOSE, label]):
            w.key(wc.VK_TAB)
            until(lambda: focus(w) == [target], f"Missing Tab target {target}", 2)
            sequence.append(focus(w))
            w.shot(f"0{index+1}-tab", .05)
        w.button(CLOSE, Access.BUTTON)
        w.wait_for("example.txt", Access.ENTRY)
        returned(w, result)
    require(path.read_bytes() == original, "Tab cycling submitted a rename")
    result["original"] = hashlib.sha256(original).hexdigest()
    require(sequence == [["取消"], ["保存名称"], [CLOSE], [label]],
            f"Tab failed to cycle through the current field and visible controls: {sequence}")


def typing(exe, root, out, result):
    path, contents, _ = sample(root)
    name = "alpha 中文 β.txt"
    with launch(exe, [path], root/"profile", out, result) as w:
        w.button("example.txt", Access.ENTRY)
        w.key(wc.VK_F2)
        require(w.wait_for("包内完整名称", Access.EDIT).focus, "Rename field has no focus")
        w.input.text("alpha")
        w.key(wc.VK_SPACE)
        # TranslateMessage queues the space character after dispatching
        # VK_SPACE. Avoid racing it with our directly posted Unicode suffix
        # on a throttled worker. The final ZIP still has to match exactly.
        time.sleep(.6)
        require(w.wait_for("包内完整名称", Access.EDIT).focus, "Rename field lost focus")
        for char in "中文 β.txt":
            w.app.check(w.hwnd)
            win32gui.PostMessage(w.hwnd, wc.WM_CHAR, ord(char), 1)
        w.record["actions"].append(["WM_CHAR", "中文 β.txt"])
        w.shot("01-entered")
        w.key(wc.VK_RETURN)
        w.wait_for(name, Access.ENTRY)
        w.shot("02-renamed")
        contents[name] = contents.pop("example.txt")
        same_archive(path, contents)
    result.update(space_key=True, unicode_characters=True, physical_ime=False)


def rename_draft(exe, root, out, result):
    path, contents, original = sample(root)
    label = "包内完整名称"
    with launch(exe, [path], root/"profile", out, result) as w:
        w.button("example.txt", Access.ENTRY)
        w.key(wc.VK_F2)
        require(w.wait_for(label, Access.EDIT).focus, "Rename field has no focus")
        w.input.text("project draft.txt ")
        w.key(wc.VK_RETURN)
        until(lambda: any("末尾有空格" in item.name for item in w.ax.snapshot()),
              "Missing trailing space diagnostic")
        require(w.wait_for(label, Access.EDIT).focus and path.read_bytes() == original,
                "Invalid proposal lost focus or changed the ZIP")
        w.shot("01-rejected")
        # Correct just the last character. Losing the draft, trimming it,
        # or selecting the entire value on rejection must fail this check.
        w.key(wc.VK_BACK)
        w.key(wc.VK_RETURN)
        name = "project draft.txt"
        w.wait_for(name, Access.ENTRY)
        contents[name] = contents.pop("example.txt")
        same_archive(path, contents)
        w.shot("02-corrected")
    result.update(original_unchanged_on_error=True, corrected_with_backspace=True)


def deep_names(exe, root, out, result):
    """Only ZIP member names are long. No extraction or external file paths."""
    from workbench_compact_sizes import resize
    from creation_controls import seed
    from itertools import accumulate

    profile = root / "profile"
    seed(profile, theme="dark", reduceMotion=True)
    steps = list(accumulate(f"第{i}层-" + "项目交接资料" * 6 + "/" for i in range(1, 9)))
    item = steps[-1] + "完整文件名-" + "内部说明" * 18 + "-终稿.txt"
    require(len(item) > 360, "Short member path")
    sample = root / "交接.zip"
    original = archive({item: b"nested", "root.txt": b"root"})
    sample.write_bytes(original)
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for("root.txt", Access.ENTRY)
        width, height = resize(w, (720, 490))
        for path in steps:
            w.button(path, Access.ENTRY)
            w.key(wc.VK_RETURN)
        w.button(item, Access.ENTRY)
        w.shot("01-interior")
        w.key(wc.VK_F2)
        label = "包内完整名称"
        require(w.wait_for(label, Access.EDIT).focus, "Rename input not focused")
        w.shot("02-draft")
        w.input.text("temporary.txt ")
        w.key(wc.VK_RETURN)
        until(lambda: any("末尾有空格" in i.name for i in w.ax.snapshot()),
              "Trailing-space diagnostic not shown")
        w.shot("03-validation")
        field = w.wait_for(label, Access.EDIT)
        require(field.focus and 0 <= field.rect[0] < field.rect[2] <= width
                and w.wait_for(CLOSE).rect[3] <= field.rect[1] < field.rect[3]
                <= w.wait_for("取消").rect[1] <= height, "Focused input is clipped")
        w.key(wc.VK_ESCAPE)
        w.absent(CLOSE)
        w.wait_for(item, Access.ENTRY)
        for index, path in enumerate(reversed(steps)):
            w.key(wc.VK_BACK)
            w.wait_for(path, Access.ENTRY)
            if index in (0, 4, 7):
                w.shot(f"04-up-{index}")
        w.wait_for("root.txt", Access.ENTRY)
    require(sample.read_bytes() == original, "Cancelled rename changed the archive")
    result.update(levels=len(steps), characters=len(item), size=[width, height],
                  keyboard_return=True, cancelled_without_write=True)


def endpoints(exe, root, out, result, count):
    """Message-to-accessible-focus time, including the UIA observer cost."""
    import math
    import statistics
    import zipfile
    from host import digest
    from metrics import job_memory
    from workbench_compact_sizes import resize

    sample = root / "endpoints.zip"
    def member(i):
        return f"row-{i:06}.txt"

    with zipfile.ZipFile(sample, "x", compression=zipfile.ZIP_STORED) as z:
        for i in range(count):
            z.writestr(member(i), b"row")
    original = digest(sample)
    with launch(exe, [sample], root/"profile", out, result) as w:
        first, last = member(0), member(count - 1)
        w.wait_for(first, Access.ENTRY)
        resize(w, (880, 560))
        w.button(first, Access.ENTRY)
        until(lambda: focus(w) == [first], "Missing first selection")
        w.shot("01-first")
        rows = result["observations"] = []
        before = job_memory(w.app)
        for i in range(124):
            key, wanted = (wc.VK_END, last) if i % 2 == 0 else (wc.VK_HOME, first)
            # An interleaved UIA query on the unchanged selection provides
            # the observer baseline. Do not subtract it from input latency.
            time.sleep(.2 if i < 4 else .05)
            control_start = time.perf_counter()
            idle_items = w.ax.snapshot()
            control_ms = 1000*(time.perf_counter()-control_start)
            expected = first if i % 2 == 0 else last
            require([node.name for node in idle_items if node.focus] == [expected],
                    "Focus did not persist between keyboard actions")
            time.sleep(.05)
            start = w.input.key(key)
            polls = 0
            while True:
                read = time.perf_counter()
                items = w.ax.snapshot()
                end = time.perf_counter()
                polls += 1
                require(end - start < 5, f"Keyboard focus stuck before {wanted}")
                focused = [item for item in items if item.focus and item.role == Access.ENTRY]
                if len(focused) == 1 and focused[0].name == wanted:
                    left, top, right, bottom = focused[0].rect
                    if (0 <= left < right <= 880*w.input.scale and
                            0 <= top < bottom <= 560*w.input.scale):
                        break
                time.sleep(.004)
            rows.append(dict(index=i, target=wanted, polls=polls, control_ms=round(control_ms, 3),
                             elapsed_ms=round(1000*(end-start), 3),
                             read_ms=round(1000*(end-read), 3)))
            if i >= 122:
                w.shot(f"02-{i}")
        after = job_memory(w.app)
        values = sorted(r["elapsed_ms"] for r in rows[4:])
        result.update(entries=count, before=before, after=after, warmups=4,
                      p50_ms=statistics.median(values),
                      p95_ms=values[math.ceil(len(values)*.95)-1],
                      p99_ms=values[math.ceil(len(values)*.99)-1])
    require(digest(sample) == original, "Browsing changed the source")
    result["unchanged"] = True


def ordinary_keys(exe, root, out, result):
    endpoints(exe, root, out, result, 1200)


def large_keys(exe, root, out, result):
    endpoints(exe, root, out, result, 100_000)


def scrolling(exe, root, out, result):
    """A keyboard user must be able to see every stop in a short dialog."""
    path, _, original = sample(root)
    with launch(exe, [path], root/"profile", out, result) as w:
        w.wait_for("example.txt", Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        w.wait_for("保存到", Access.EDIT)
        w.button("完成选项")
        w.wait_for("完成后关闭窗口")
        w.button("保存到", Access.EDIT)
        until(lambda: focus(w) == ["保存到"], "No focus on destination")
        scale = w.input.scale
        w.input.resize(round(770*scale), round(435*scale))
        w.shot("01-short", .45)
        points = result["tabs"] = []
        for index in range(30):
            previous = focus(w)
            w.key(wc.VK_TAB)
            until(lambda: bool(focus(w)) and focus(w) != previous, "Tab did not move", 2)
            name, = focus(w)
            if name in ("完成选项", "保存到"):
                w.shot(f"{index+2:02d}-fold")

            def visible():
                row = w.wait_for(name)
                header, footer = w.wait_for(CLOSE), w.wait_for("取消")
                return (name in (CLOSE, "取消", "解压") or
                        header.rect[3] <= row.rect[1] < row.rect[3] <= footer.rect[1])

            points.append(dict(name=name, before=w.wait_for(name).rect))
            until(visible, f"Tab focus remained clipped behind the header or footer: {name}", 2)
            points[-1]["after"] = w.wait_for(name).rect
            if name == "保存到":
                break
        names = [p["name"] for p in points]
        require(names[-1] == "保存到" and "完成后关闭窗口" in names and CLOSE in names,
                f"Skipped controls in short modal: {names}")
        start = w.wait_for("保存到", Access.EDIT).rect
        w.wheel(4, x=146, y=225)
        until(lambda: w.wait_for("保存到", Access.EDIT).rect[1] < start[1] - 40,
              "The focused body could not scroll manually", 2)
        end = w.wait_for("保存到", Access.EDIT).rect
        w.shot("40-manual", .4)
        require(w.wait_for("保存到", Access.EDIT).rect == end and focus(w) == ["保存到"],
                "A redraw recentered the focused field after wheel scrolling")
        result["manual"] = dict(before=start, after=end)
        w.key(wc.VK_ESCAPE)
        w.absent(CLOSE)
    require(path.read_bytes() == original, "Tab navigation modified the archive")
    result["original"] = hashlib.sha256(original).hexdigest()


@cached_observation
def dialog_button(w, name):
    """Return one verified child of this run's private root, never a global match."""
    require(name in (CONFIRM, "取消"), "Unexpected button request")
    ax = w.ax
    w.app.check(w.hwnd)
    nodes = ax.root.FindAllBuildCache(ax.api.TreeScope_Children, ax.filter, ax.query)
    matches = []
    for index in range(nodes.Length):
        node = nodes.GetElement(index)
        if (node.CachedProcessId == w.app.pid and node.CachedControlType == Access.BUTTON
                and node.CachedName == name):
            matches.append(node)
    require(len(matches) == 1, f"Missing or ambiguous button {name}")
    return matches[0]


def automation(exe, root, out, result):
    path, _, original = sample(root)
    with launch(exe, [path], root/"profile", out, result) as w:
        review(w, path)
        dialog_button(w, CONFIRM).SetFocus()
        w.record["actions"].append(["SetFocus", CONFIRM])
        until(lambda: focus(w) == [CONFIRM], "UIA did not focus the confirmation button")
        w.shot("01-focus")
        require(path.read_bytes() == original, "Focus invoked the command")
        cancel = dialog_button(w, "取消")
        api = w.ax.api
        pattern = cancel.GetCurrentPattern(getattr(api, "UIA_InvokePatternId", 10000))
        w.app.check(w.hwnd)
        pattern.QueryInterface(api.IUIAutomationInvokePattern).Invoke()
        w.record["actions"].append(["Invoke", "取消"])
        w.absent(CONFIRM)
        w.wait_for("example.txt", Access.ENTRY)
        w.shot("02-cancel")
        returned(w, result)
    require(path.read_bytes() == original, "UIA focus or cancellation changed the archive")
    result.update(focus_only=True, invoke_cancel=True,
                  original=hashlib.sha256(original).hexdigest())


def confirmation(exe, root, out, result):
    for n, key in enumerate([wc.VK_RETURN, wc.VK_SPACE], 1):
        folder = root/f"run-{n}"
        folder.mkdir()
        path, contents, original = sample(folder)
        with launch(exe, [path], folder/"profile", out, result) as w:
            review(w, path)
            for expected in (CLOSE, "取消", CONFIRM):
                w.key(wc.VK_TAB)
                until(lambda: focus(w) == [expected], f"Wrong keyboard target before {expected}", 2)
            w.shot(f"0{n}-confirm")
            message(w, key, "held")
            message(w, key, "release")
            require(focus(w) == [CONFIRM] and path.read_bytes() == original,
                    "A repeat or standalone release executed the command")
            w.key(key)
            del contents["example.txt"]
            until(lambda: same_archive(path, contents), "The intended member was not removed")
            w.wait_for("keep.txt", Access.ENTRY)
            w.shot(f"0{n}-after")
        result.setdefault("confirmed", []).append(key)


if __name__ == "__main__":
    raise SystemExit(main({fn.__name__: fn for fn in (checkbox, tabs, fields, typing, rename_draft, deep_names, ordinary_keys, large_keys, confirmation, automation, scrolling)}))
