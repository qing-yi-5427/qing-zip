"""Exercise the shortest distinguishing parent names of live archive tabs.

Both archives and their contents are generated under the disposable root.
Verify UIA identities before clicking the intended tab or its close button.
No global keys, clipboard, shell actions, member edits or file deletion.
"""
from __future__ import annotations

import win32api
import win32con as wc
import win32gui

from browser import only, title, zip_file
from host import digest
from workbench import Access, archive, launch, main, require, until

ARCHIVE = "报告.zip"


def strip(w):
    items = w.ax.snapshot()
    tabs = sorted(i.name for i in items if i.role == Access.TAB)
    close = sorted(i.name for i in items if i.role == Access.BUTTON and "关闭标签" in i.name)
    return dict(tabs=tabs, close=close)


def unique(labels, caption):
    # Normalize the typographic spacing, not the spelling or path.
    matches = [s for s in labels if s.split() == caption.split()]
    require(len(matches) == 1, f"Expected one {caption!r} in {labels}")
    return matches[0]


def hover(w, label):
    from PIL import Image, ImageChops
    before = w.record["captures"][-1]["image"]
    x, y = w.ax.point(label, Access.TAB)
    scale = w.input.scale
    w.app.check(w.hwnd)
    win32gui.PostMessage(w.hwnd, wc.WM_MOUSEMOVE, 0,
                         win32api.MAKELONG(round(x * scale), round(y * scale)))
    w.record["actions"].append(["hover", label])
    w.shot("03-path", 1.4)
    # A full source path must be visible *below* the 48 DIP tab strip.
    # Compare against the same selected archive in the preceding shot.
    # This works for either ink/background polarity.
    _, top, _, _ = w.app.info(w.hwnd)["rect"]
    client_y = win32gui.ClientToScreen(w.hwnd, (0, 0))[1] - top
    with Image.open(w.out / before) as a, Image.open(w.out / "03-path.png") as b:
        diff = ImageChops.difference(a.convert("RGB"), b.convert("RGB")).convert("L")
        band = (0, client_y + round(51 * scale), a.width, client_y + round(71 * scale))
        changed = sum(diff.crop(band).histogram()[64:])
        w.record["path_hint_pixels"] = changed
        require(changed >= 1200, f"Missing visible path below the tabs: {changed} pixels")


def scenario(folders):
    def run(exe, root, out, result):
        sources = {}
        for folder in folders:
            path = root / folder / ARCHIVE
            path.parent.mkdir(parents=True)
            team = path.relative_to(root).parts[0]
            with path.open("xb") as f:
                f.write(archive({team + ".txt": team.encode()}))
            sources[team] = path

        # Do not use basename-keyed hashes for same-name files.
        before = {team: digest(p) for team, p in sources.items()}
        result["originals"] = before
        try:
            with launch(exe, list(sources.values()), root / "profile", out, result) as w:
                until(lambda: len(strip(w)["tabs"]) == 2, "Missing one same-name archive")
                w.shot("01-open")
                state = result["strip"] = strip(w)
                labels = [f"{ARCHIVE}  ·  {folder}" for folder in folders]
                result["expected"] = labels
                tabs = [unique(state["tabs"], label) for label in labels]
                for i, team in enumerate(sources):
                    w.button(tabs[i], Access.TAB)
                    only(w, team + ".txt")
                    title(w, tabs[i])
                    w.shot(f"0{i + 2}-selected")
                    active = strip(w)
                    require(active["tabs"] == state["tabs"], "Switching changed the names of live tabs")
                    close = [unique(active["close"], "关闭标签  ·  " + label +
                                    ("  Ctrl+W" if i == j else ""))
                             for j, label in enumerate(labels)]
                    result.setdefault("active", []).append(active)
                hover(w, tabs[0])

                # Keep the second archive active while closing the first.
                w.button(close[0], Access.BUTTON)
                until(lambda: strip(w)["tabs"] == [ARCHIVE], "Remaining tab kept a stale suffix")
                only(w, list(sources)[1] + ".txt")
                title(w, ARCHIVE)
                result["remaining"] = strip(w)
                unique(result["remaining"]["close"], "关闭标签  ·  " + ARCHIVE + "  Ctrl+W")
                w.shot("04-kept")
        finally:
            result["after"] = {team: digest(p) for team, p in sources.items()}
            require(result["after"] == before, "An original ZIP changed")

    return run


def nested(exe, root, out, result):
    teams = ["甲", "乙"]
    paths = [zip_file(root, team + ".zip", {ARCHIVE: archive({team + ".txt": b"nested"})})
             for team in teams]
    before = {p.name: digest(p) for p in paths}
    result["originals"] = before
    try:
        with launch(exe, paths, root / "profile", out, result) as w:
            until(lambda: len(strip(w)["tabs"]) == 2, "Missing outer archive")
            for i, path in enumerate(paths):
                w.button(path.name, Access.TAB)
                title(w, path.name)
                w.button(ARCHIVE, Access.ENTRY)
                w.submit()
                only(w, teams[i] + ".txt")
                w.shot(f"0{i+1}-child")
            state = result["strip"] = strip(w)
            labels = [unique(state["tabs"], ARCHIVE + "  ·  " + p.name) for p in paths]
            require(len(state["tabs"]) == len(state["close"]) == 4, "Missing nested tabs")
            for label, team in zip(labels, teams):
                w.button(label, Access.TAB)
                title(w, label)
                only(w, team + ".txt")
            hover(w, labels[0])
    finally:
        require({p.name: digest(p) for p in paths} == before, "Outer ZIP changed")


if __name__ == "__main__":
    raise SystemExit(main(dict(single=scenario(("左侧", "右侧")),
                               double=scenario((r"甲\资料", r"乙\资料")), nested=nested)))
