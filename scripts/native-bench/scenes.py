"""Define and validate equivalent Windows archive actions during calibration only."""
from __future__ import annotations

import time

import win32con as wc
import win32gui

from benchmark import MARKER, SIZES
from host import require
from native_access import Access
from transition import distance, gray


STEPS = ("sort_desc", "extract_menu", "first_dialog", "dismiss", "settings", "tools", "files",
         "narrow", "restore", "search_focus", "search", "clear", "light", "dark")
PREPARATION = ("search_focus", "light")
SEARCH = "B000024"
RESULT = SEARCH + "-项目记录.txt"


def action(name, source, client, *, page=None, ui=None):
    """Return the logical client point or key sequence for private WM_* replay."""
    require((page is None) != (ui is None), "Expected one calibration observer")
    if name in ("dismiss", "clear"):
        return ["key", wc.VK_ESCAPE]
    if name in ("narrow", "restore"):
        w, h = client
        return ["resize", w - 180, h - 120] if name == "narrow" else ["resize", w, h]
    if name == "search":
        return ["text", SEARCH]
    selector, label, role = {
        "sort_desc": ("button[data-sort=name]", "按名称排序", Access.BUTTON),
        "extract_menu": ("button[data-action=extract-menu]", "解压方式", Access.BUTTON),
        "first_dialog": ("#oa-menu [data-action=extract-standard]", "普通解压…", Access.MENU),
        "settings": ("button[data-view=settings]", "设置", Access.BUTTON),
        "tools": ("button[data-view=tools]", "工具箱", Access.BUTTON),
        "files": ("button[data-view=files]", source.name, Access.TAB),
        "search_focus": ("#qa-search", "搜索名称或路径", Access.EDIT),
        "light": ("button[data-theme=light]", "浅色模式", Access.BUTTON),
        "dark": ("button[data-theme=dark]", "深色模式", Access.BUTTON),
    }[name]
    point = page.position(selector) if page else ui.point(label, role)
    require(point is not None, f"Missing visible control for {name}")
    return ["click", *point]


def first(name, case):
    if name == "initial":
        return MARKER
    if name == "search":
        return RESULT
    return f"B{SIZES[case]-1:06d}-项目记录.txt"


def legacy_state(page, name, case, size, scale):
    page.settle()
    w, h = [round(px / scale) for px in size]
    page.wait(f"innerWidth === {w} && innerHeight === {h}")
    if name in ("settings", "tools"):
        page.wait(f"!!document.querySelector('button[data-view={name}][aria-current=true]')")
    elif name == "extract_menu":
        page.wait("!!document.querySelector('#oa-menu [data-action=extract-standard]')")
    elif name == "first_dialog":
        page.wait("document.activeElement.id==='qa-destination'")
    else:
        if name == "dismiss":
            page.wait("document.querySelector('#qa-overlay').hidden")
        if name == "search_focus":
            page.wait("document.activeElement.id==='qa-search'")
        if name in ("light", "dark"):
            page.wait(f"!!document.querySelector('button[data-theme={name}][aria-pressed=true]')")
        state = page.listing(first(name, case), 1 if name == "search" else SIZES[case])
        require(state["document_visible"] and state["device_pixel_ratio"] == scale,
                "Legacy document is hidden or scaled differently")
        return state
    return dict(view=name)


def native_state(ui, name, case):
    target = {
        "extract_menu": ("普通解压…", Access.MENU),
        "first_dialog": ("保存到", Access.EDIT),
        "settings": ("使用说明", Access.BUTTON),
        "tools": ("搜索工具", Access.EDIT),
        "dismiss": ("按名称排序", Access.BUTTON),
        "search_focus": ("搜索名称或路径", Access.EDIT),
        "light": ("深色模式", Access.BUTTON),
        "dark": ("跟随系统", Access.BUTTON),
    }
    ui.find(*target.get(name, (first(name, case), Access.ENTRY)))
    items = ui.snapshot()
    rows = [i for i in items if i.role == Access.ENTRY]
    focus = [i.name for i in items if i.focus]
    issues = []
    if name in ("extract_menu", "first_dialog"):
        if rows:
            issues.append("background entries exposed")
        if name == "first_dialog" and focus != ["保存到"]:
            issues.append("dialog destination does not advertise input focus")
    elif name in ("settings", "tools"):
        require(not rows, "Archive rows still exposed on a utility page")
    else:
        require(rows and rows[0].name == first(name, case), "Unexpected first native row")
        if name == "search":
            require(len(rows) == 1, "Expected exactly one visible search result")
        if name in ("search_focus", "search") and focus != ["搜索名称或路径"]:
            issues.append("search does not advertise input focus")
    return dict(visible=len(rows), first=rows[0].name if rows else None,
                focus=focus, accessibility_findings=issues)


def row_box(page, ui, hwnd, scale):
    """Require the actual result text, not an empty or still-filtering results area."""
    if page:
        rect = page.js("""(() => {
            const r = document.querySelector('#qa-rows tr[data-row]').getBoundingClientRect();
            return [r.left, r.top, r.right, r.bottom];
        })()""")
        l, t, r, b = [round(v * scale) for v in rect]
    else:
        l, t, r, b = ui.find(RESULT, Access.ENTRY).rect
    x, y, right, bottom = win32gui.GetWindowRect(hwnd)
    cx, cy = win32gui.ClientToScreen(hwnd, (0, 0))
    box = [l + cx - x, t + cy - y, min(r, l + round(256*scale)) + cx - x, b + cy - y]
    require(0 <= box[0] < box[2] <= right-x and 0 <= box[1] < box[3] <= bottom-y,
            "Search result capture left its parent window")
    return box


def theme_reference(capture, row):
    """Untimed only. CSS/UIA state can precede a finished theme change."""
    # A single calibration capture may still contain a transient frame tint.
    # Keep the full image, including the window edges, in both phases. Require
    # two quiet intervals on both builds without changing timed matching.
    previous = capture()
    earlier = gray(previous)
    stable = 0
    readings = row["calibration_deltas"] = []
    for _ in range(12):
        time.sleep(.125)
        current = capture()
        require(current.size == previous.size, "Geometry changed during theme calibration")
        frame = gray(current)
        delta = distance(earlier, frame)
        readings.append(round(delta, 6))
        stable = stable + 1 if delta <= .05 else 0
        if stable == 2:
            return current
        earlier = frame
    raise TimeoutError("Theme did not settle during calibration")


def settled_step(app, hwnd, control, name, case, row, *, page=None, ui=None):
    """Allow transitions to finish before deriving an independent replay template."""
    size = tuple(app.info(hwnd)["client"][2:])
    if page:
        state = legacy_state(page, name, case, size, control.scale)
        page.settle()
    else:
        state = native_state(ui, name, case)
    time.sleep(.25)
    if ui:
        state = native_state(ui, name, case)
    row["state"] = state
    if name == "search":
        row["result_box"] = row_box(page, ui, hwnd, control.scale)
    if name in ("light", "dark"):
        return theme_reference(lambda: app.capture(hwnd), row)
    return app.capture(hwnd)
