"""Private native workbench, temporary settings, no OS integration.

Exercise nine settings checkboxes on a short client. Only reduced motion is
activated, then restored. Check focus within both page viewports and keyboard scrolling in Help.
"""
from functools import partial

from PIL import Image
import win32con as wc
import win32gui

from creation_controls import read_prefs, seed
from workbench import Access, cached_observation, launch, main, require, until
from workbench_focus import focus, message
from workbench_tool_return import private

MOTION = "减少动态效果"
LAST = "关于与开源许可"
CHECKS = [
    "显示压缩包侧栏", "显示状态栏", MOTION, "默认使用智能解压", "完成后打开结果位置",
    "完成后关闭窗口", "默认使用深度解压", "添加文件时保留来源访问时间", "解压成功后保存用过的密码",
]
CHECKBOX = 50002


@cached_observation
def motion_state(w):
    ax = w.ax
    w.app.check(w.hwnd)
    api = ax.api
    prop = getattr(api, "UIA_ToggleToggleStatePropertyId", 30086)
    query = ax.client.CreateCacheRequest()
    for key in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId,
                api.UIA_ControlTypePropertyId, api.UIA_HasKeyboardFocusPropertyId, prop):
        query.AddProperty(key)
    nodes = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    found = []
    for index in range(nodes.Length):
        item = nodes.GetElement(index)
        if (item.CachedProcessId == w.app.pid and item.CachedName == MOTION
                and item.CachedControlType == CHECKBOX and item.CachedHasKeyboardFocus):
            found.append(item.GetCachedPropertyValue(prop))
    require(found in ([0], [1]), f"Expected a unique focused motion checkbox, got {found}")
    return int(found[0])


def ring(w, result):
    """Check both horizontal edges in blank space after the short label."""
    shot = w.shot("02-motion-focus")
    row = w.wait_for(MOTION, CHECKBOX)
    require(row.focus and shot["focused"] == [MOTION], "Focus moved before the frame")
    w.app.check(w.hwnd)
    x0, y0, x1, y1 = win32gui.GetWindowRect(w.hwnd)
    cx, cy = win32gui.ClientToScreen(w.hwnd, (0, 0))
    l, t, r, b = row.rect
    margin = max(4, round(3*w.input.scale))
    with Image.open(w.out / shot["image"]) as image:
        require(image.size == (x1-x0, y1-y0), "Screenshot is not window-relative")
        pixels = image.convert("RGB")
        scores = []
        for fraction in (.60, .70, .80):
            x = cx-x0+round(l+(r-l)*fraction)
            bg = pixels.getpixel((x, cy-y0+(t+b)//2))
            for edge in (t, b):
                scores.append(max(
                    max(abs(a-c) for a, c in zip(pixels.getpixel((x, cy-y0+edge+dy)), bg))
                    for dy in range(-margin, margin+1)
                ))
    result["ring_peak_deltas"] = scores
    require(min(scores) >= 40, f"Indistinct keyboard focus outline {scores}")


def toggle_once(w, profile, result):
    require(motion_state(w) == 0, "Expected reduced motion initially off")
    ring(w, result)
    for key, expected in [(wc.VK_SPACE, 1), (wc.VK_RETURN, 0)]:
        require(focus(w) == [MOTION] and motion_state(w) == 1-expected, "Unsafe key target")
        states = {"key": key}
        result.setdefault("states", []).append(states)
        for phase in ("press", "held", "release"):
            require(focus(w) == [MOTION], "Lost checkbox focus")
            message(w, key, phase)
            if phase == "press":
                until(lambda: motion_state(w) == expected, "No toggle on key-down", 2)
            states[phase] = motion_state(w)
            require(states[phase] == expected, f"Extra toggle after {phase}")
        until(lambda: read_prefs(profile).get("reduceMotion") is bool(expected),
              "Private preference did not match the checkbox", 4)
        w.shot("03-space" if expected else "04-enter")


def inspect(exe, root, out, result, *, theme):
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Expected an isolated native executable")
    profile = root / "profile"
    seed(profile, theme=theme, status=True, reduceMotion=False)
    with launch(exe, [], profile, out, result) as w:
        private(w, exe, profile)
        w.wait_for("打开压缩包", Access.BUTTON)
        scale = w.input.scale
        w.input.resize(round(734*scale), round(518*scale))
        w.key(wc.VK_F5)
        w.wait_for("跟随系统", Access.BUTTON)
        first = w.shot("01-short", .45)
        _, _, width, height = first["client"]
        require(height <= round(530*scale), "Expected the short-window regression case")
        top, bottom = round(48*scale), height-round(34*scale)
        require(w.wait_for(LAST, Access.BUTTON).rect[3] > bottom, "No off-screen target")
        result.update(theme=theme, viewport=[0, top, width, bottom], stops=[], checked=[])
        for _ in range(72):
            name = step(w, result)
            if name not in CHECKS and name != LAST:
                continue
            role = Access.BUTTON if name == LAST else CHECKBOX

            def visible():
                item = w.wait_for(name, role)
                l, t, r, b = item.rect
                return item.focus and 0 <= l < r <= width and top <= t < b <= bottom

            until(visible, f"Clipped setting after Tab: {name}", 2)
            item = w.wait_for(name, role)
            result.setdefault("visible", []).append([name, item.rect])
            if name == LAST:
                break
            result["checked"].append(name)
            require(result["checked"] == CHECKS[:len(result["checked"])], "Unexpected tab order")
            if name == MOTION:
                toggle_once(w, profile, result)
        require(result["stops"][-1] == LAST and result["checked"] == CHECKS,
                "The settings traversal skipped a checkbox or the final link")
        w.shot("05-fully-visible")
        before = w.wait_for(LAST, Access.BUTTON).rect
        w.wheel(-4, x=440, y=240)
        until(lambda: w.wait_for(LAST, Access.BUTTON).rect[1] > before[1]+40,
              "Wheel did not scroll away from keyboard focus", 2)
        after = w.wait_for(LAST, Access.BUTTON).rect
        w.shot("06-manual", .45)
        require(w.wait_for(LAST, Access.BUTTON).rect == after and focus(w) == [LAST],
                "A redraw undid manual scrolling or lost focus")
        result["manual"] = dict(before=before, after=after)
    require(read_prefs(profile).get("reduceMotion") is False, "Reduced motion was not restored")


def step(w, result):
    previous = focus(w)
    w.key(wc.VK_TAB)
    until(lambda: len(current := focus(w)) == 1 and current != previous,
          "Tab did not move to a single named target", 3)
    name, = focus(w)
    result["stops"].append(name)
    return name


def toolbox(exe, root, out, result):
    profile = root / "profile"
    seed(profile, theme="dark", status=True, reduceMotion=True)
    with launch(exe, [], profile, out, result) as w:
        private(w, exe, profile)
        w.button("工具箱", Access.BUTTON)
        w.wait_for("搜索工具", Access.EDIT)
        scale = w.input.scale
        w.input.resize(round(734*scale), round(518*scale))
        _, _, width, height = w.shot("01-short", .45)["client"]
        header = w.wait_for("搜索工具", Access.EDIT).rect
        top, bottom = header[3], height-round(32*scale)
        first, last = "批量处理", "性能测试"
        initial = w.wait_for(first, Access.BUTTON).rect
        result.update(header=header, stops=[], checks={})
        titles = [w.wait_for(label).rect for label in ("压缩与文件", "检查与恢复", "系统与引擎")]
        result["headings"] = titles
        require(all(b-t >= round(16*scale) for _, t, _, b in titles)
                and header[3] < titles[0][1] < titles[0][3] < initial[1],
                "A section header collapsed when the list overflowed")
        require(w.wait_for(last, Access.BUTTON).rect[3] > bottom, "No off-screen tool")
        for _ in range(70):
            name = step(w, result)
            if name not in (first, "核对 SHA-256 清单", "编辑副本", "文件关联", last):
                continue

            def visible():
                item = w.wait_for(name, Access.BUTTON)
                l, t, r, b = item.rect
                return item.focus and 0 <= l < r <= width and top < t < b <= bottom

            until(visible, f"Tab left {name} clipped", 3)
            result["checks"][name] = w.wait_for(name, Access.BUTTON).rect
            if name == last:
                break
        require(len(result["checks"]) == 5 and result["stops"][-1] == last,
                "Skipped tools or did not reach the end")
        w.shot("02-final")
        require(result["checks"][last][2] + round(12*scale) <= header[2]+1,
                "Tool button overlaps the scrollbar")
        require(w.wait_for("搜索工具", Access.EDIT).rect == header, "Search moved with results")
        w.key(wc.VK_HOME)
        until(lambda: w.wait_for(first, Access.BUTTON).rect == initial, "Home lost top edge", 3)
        w.shot("03-top")
        w.key(wc.VK_END)
        until(lambda: w.wait_for(last, Access.BUTTON).rect[3] <= bottom, "End lost bottom edge", 3)
        w.shot("04-bottom")
        require(w.wait_for("搜索工具", Access.EDIT).rect == header and focus(w) == [last],
                "Scrolling moved the filter or activated a different command")


def reading(exe, root, out, result):
    profile = root / "profile"
    seed(profile, theme="light", reduceMotion=True)
    with launch(exe, [], profile, out, result) as w:
        private(w, exe, profile)
        w.button("主菜单")
        w.button("使用说明", Access.MENU)
        w.wait_for("键盘操作")
        scale = w.input.scale
        w.input.resize(round(764*scale), round(568*scale))
        first = "Ctrl + O  打开压缩包"
        last = "保存和恢复"
        w.wait_for("Shift + F10  打开当前项的快捷菜单，也可按菜单键")
        w.shot("01-help", .45)
        start = w.wait_for(first).rect
        footer = w.wait_for("关闭", Access.BUTTON).rect
        require(w.wait_for(last).rect[3] > footer[1], "Expected scrollable help")
        result["positions"] = []
        for key, direction in [(wc.VK_DOWN, -1), (wc.VK_UP, 1), (wc.VK_NEXT, -1),
                               (wc.VK_PRIOR, 1), (wc.VK_END, -1), (wc.VK_HOME, 1)]:
            old = w.wait_for(first).rect[1]
            w.key(key)
            until(lambda: (w.wait_for(first).rect[1] - old) * direction > 8,
                  "Help did not scroll in the expected direction", 3)
            now = w.wait_for(first).rect
            result["positions"].append([key, now, w.wait_for(last).rect])
            require(w.wait_for("关闭", Access.BUTTON).rect == footer, "Footer moved")
            if key == wc.VK_NEXT:
                require(old - now[1] > 90 * scale, "Page was just a line")
                w.shot("02-paged")
            if key == wc.VK_END:
                require(0 < w.wait_for(last).rect[3] < footer[1], "Final section hidden")
                w.shot("03-bottom")
            if direction > 0:
                require(now == start, "Reading keys did not return to the original position")
        w.shot("04-restored")
        w.key(wc.VK_ESCAPE)
        w.absent(last)


if __name__ == "__main__":
    themes = {theme: partial(inspect, theme=theme) for theme in ("light", "dark")}
    raise SystemExit(main({**themes, "toolbox": toolbox, "reading": reading}))
