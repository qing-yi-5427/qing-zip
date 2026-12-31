"""Private UIA controls for native archive creation. No system input or clipboard."""
from __future__ import annotations

import json
import time

import win32con as wc

from host import environment
from workbench import Access, require, until


def settings(profile):
    return profile / "local/qing-zip/native/settings-v1.json"


def seed(profile, **preferences):
    environment(profile, False, {})
    target = settings(profile)
    target.parent.mkdir(parents=True, exist_ok=True)
    with target.open("x", encoding="utf-8") as out:
        json.dump(dict(schema=1, preferences=preferences), out)


def read_prefs(profile):
    path = settings(profile)
    if not path.is_file():
        return {}
    require(path.resolve().is_relative_to(profile.resolve()), "Unexpected preference path")
    record = json.loads(path.read_bytes())
    require(record["schema"] == 1, "Unrecognized preferences")
    return record["preferences"]


def add_path(w, source):
    require(source.is_file() and str(source).isascii(), "Expected a disposable ASCII input")
    w.button("输入路径", Access.BUTTON)
    require(w.wait_for("文件或文件夹", Access.EDIT).focus, "Source field not focused")
    w.input.text(str(source))
    w.button("加入清单", Access.BUTTON)
    w.absent("加入清单")
    w.wait_for("文件  " + source.name)


def begin(w, source=None, *, shell=False):
    """Make space for advanced controls while retaining the actual sheet scroll path."""
    if not shell:
        w.button("新建压缩包")
    w.wait_for("开始压缩", Access.BUTTON)
    scale = w.input.scale
    w.input.resize(round(scale*860), round(scale*1100))
    time.sleep(.20)
    if source is not None:
        add_path(w, source)
    w.button("高级选项")
    w.wait_for("分卷大小", Access.EDIT)


def combo(w, label):
    values = [item for item in w.ax.snapshot() if item.name.startswith(label + " ")]
    require(len(values) == 1, f"Missing or duplicate combo {label}: {[item.name for item in values]}")
    return values[0]


def token(value):
    return value.split()[0]


def current(w, label):
    return token(combo(w, label).name[len(label)+1:])


def click(w, name, role=None):
    """Scroll a creation body item clear of the title and submit bar before clicking."""
    for _ in range(14):
        item = w.wait_for(name, role)
        top = 78*w.input.scale
        # The footer has a border and rounded DPI coordinates. A centre on
        # its top edge may dispatch to the footer instead of the last row.
        bottom = w.wait_for("开始压缩", Access.BUTTON).rect[1] - 17*w.input.scale
        middle = (item.rect[1] + item.rect[3]) / 2
        if top < middle < bottom:
            w.button(name, role)
            return
        w.wheel(-2 if middle <= top else 2)
    raise TimeoutError(f"Unable to show {name} in creation sheet")


def menu(w, label):
    click(w, combo(w, label).name)
    # Opening a menu and publishing its accessibility tree are distinct
    # operations. Poll for the tree without sending another click.
    items = []

    def opened():
        items[:] = [item for item in w.ax.snapshot() if item.role == Access.MENU]
        return bool(items)

    until(opened, f"No choices for {label}", timeout=3)
    options = [token(item.name) for item in items]
    require(len(set(options)) == len(options), f"Ambiguous choices for {label}")
    return items, options


def choices(w, label):
    _, values = menu(w, label)
    w.key(wc.VK_ESCAPE)
    w.wait_for("开始压缩", Access.BUTTON)
    return values


def choose(w, label, value):
    """Keyboard navigation also covers options initially below the popup viewport."""
    value = str(value)
    items, options = menu(w, label)
    require(value in options, f"{label} missing {value}: {options}")
    index = options.index(value)
    from_end = index > len(items) // 2
    w.key(wc.VK_END if from_end else wc.VK_HOME)
    for _ in range(len(items) - 1 - index if from_end else index):
        w.input.key(wc.VK_UP if from_end else wc.VK_DOWN)
    selected = items[index].name
    until(lambda: any(x.role == Access.MENU and x.name == selected and x.focus for x in w.ax.snapshot()),
          f"Menu highlight did not move to {selected}", timeout=3)
    w.submit()
    w.wait_for("开始压缩", Access.BUTTON)
    require(current(w, label) == value, f"{label} did not retain {value}")


def number(w, label, value, *, previous=""):
    click(w, label, Access.EDIT)
    until(lambda: w.wait_for(label, Access.EDIT).focus, f"No input focus for {label}", timeout=3)
    if previous:
        w.input.key(wc.VK_END)
        for _ in previous:
            w.input.key(wc.VK_BACK)
    if value:
        w.input.text(str(value))
    time.sleep(.045)


def complete(w, *, timeout=10):
    w.button("开始压缩", Access.BUTTON)
    # The independent shell window stays open on its result page. The
    # workbench returns to the home page with a completed task row.
    until(lambda: any(item.name == "查看结果" or
                      (item.name.startswith("创建压缩包  ·  ") and item.name.endswith("  ·  已完成"))
                      for item in w.ax.snapshot()), "No completed creation task", timeout=timeout)
