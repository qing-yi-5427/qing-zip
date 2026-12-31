"""Exercise hiding an active sort, editing columns and reopening two tabs.

Only the private workbench desktop, synthetic ZIPs and the disposable profile
are used. Send width digits only to the verified, focused column width editor.
"""
from __future__ import annotations

import zipfile

from browser import hashes, view
from creation_controls import read_prefs, seed
from workbench import Access, launch, main, require, until
from workbench_focus import focus
from workbench_sort_headers import order

INITIAL = [
    ("name", 226, False),  # A stale preference must not hide the name.
    ("comment", 120, True),
    ("size", 112, True),
    ("packed_size", 104, True),
    ("type", 94, False),
    ("modified", 160, False),
]
FINAL = [
    ("name", 226, True),
    ("comment", 120, False),
    ("packed_size", 156, True),
    ("size", 112, True),
]
START = [("名称", 226), ("注释", 120), ("大小", 112), ("压缩后", 104)]
HIDDEN = [("名称", 226), ("大小", 112), ("压缩后", 104)]
MOVED = [("名称", 226), ("压缩后", 156), ("大小", 112)]
DIALOG = "选择列与宽度…"
WIDTH = "选中列宽度"


def make_source(path):
    # Name order ABC, stored order CBA, size order BAC, comment order BCA.
    names = [f"{path.stem}-{c}.txt" for c in "abc"]
    comments = (b"zulu", b"alpha", b"middle")
    with zipfile.ZipFile(path, "x") as archive:
        for i in (2, 1, 0):
            entry = zipfile.ZipInfo(names[i], (2025, 8, 18, 9, 30, 0))
            entry.comment = comments[i]
            archive.writestr(entry, b"x" * (4, 0, 7)[i])
    with zipfile.ZipFile(path) as archive:
        require(archive.testzip() is None, "Invalid synthetic ZIP")
        require(tuple(archive.getinfo(n).comment for n in names) == comments,
                "Missing per-file ZIP comment")
    return names


def columns(w, expected, stem):
    wanted = [f"按{label}排序" for label, _ in expected]

    def headers():
        return sorted((i.rect[0], i.name, i.rect) for i in w.ax.snapshot()
                      if i.role == Access.BUTTON and i.name.startswith("按")
                      and i.name.endswith("排序"))

    until(lambda: [name for _, name, _ in headers()] == wanted, f"Expected headings {wanted}")
    actual = headers()
    require([name for _, name, _ in actual] == wanted, "Unstable column layout")
    w.record.setdefault("headings", {})[stem] = actual
    for (_, name, (left, _, right, _)), (_, width) in zip(actual, expected):
        require(abs(right - left - width * w.input.scale) <= 2,
                f"Wrong column width for {name}: {right - left} vs {width} DIP")
    w.shot(stem)


def preference_matches(profile):
    prefs = read_prefs(profile)
    specs = [(c["id"], c["width"], c["visible"]) for c in prefs.get("columns", [])]
    return prefs.get("fitColumns") is False and specs[:len(FINAL)] == FINAL


def tabs(exe, root, out, result):
    profile = root / "profile"
    seed(profile, fitColumns=False, reduceMotion=True,
         columns=[dict(id=k, width=v, visible=visible) for k, v, visible in INITIAL])
    sources = {p: make_source(p) for p in (root / "first.zip", root / "second.zip")}
    before = hashes(sources)
    with launch(exe, list(sources), profile, out, result) as w:
        for p, names in sources.items():
            w.button(p.name, Access.TAB)
            order(w, names)
            w.button("按注释排序", Access.BUTTON)
            order(w, names[1:] + names[:1])
            columns(w, START, "01-comment-" + p.stem)
        view(w, DIALOG)
        w.wait_for("✓    名称", Access.ENTRY)
        w.button("显示或隐藏", Access.BUTTON)
        w.wait_for("名称列始终显示。")
        w.wait_for("✓    名称", Access.ENTRY)
        w.shot("02-name-required")
        w.button("✓    注释", Access.ENTRY)
        w.button("显示或隐藏", Access.BUTTON)
        w.wait_for("—    注释", Access.ENTRY)
        w.button("应用", Access.BUTTON)
        w.wait_for("按名称排序", Access.BUTTON)
        for p, names in sources.items():
            w.button(p.name, Access.TAB)
            order(w, names)
            columns(w, HIDDEN, "03-fallback-" + p.stem)
            # A first click must toggle the already active name sort.
            w.button("按名称排序", Access.BUTTON)
            order(w, names[::-1])
            w.button("按名称排序", Access.BUTTON)
            order(w, names)
        view(w, DIALOG)
        w.button("✓    压缩后", Access.ENTRY)
        w.button(WIDTH, Access.EDIT)
        until(lambda: focus(w) == [WIDTH], "Column width edit lacks focus", 2)
        w.input.text("156")
        w.record["actions"].append(["width", 156])
        w.button("设置所选列宽度", Access.BUTTON)
        w.button("上移", Access.BUTTON)
        w.shot("04-move")
        w.button("应用", Access.BUTTON)
        until(lambda: preference_matches(profile), "Column order or width did not persist")
        for p, names in sources.items():
            w.button(p.name, Access.TAB)
            order(w, names)
            columns(w, MOVED, "05-custom-" + p.stem)
    require(preference_matches(profile), "Closing changed column preferences")
    with launch(exe, list(sources), profile, out, result) as w:
        for p, names in sources.items():
            w.button(p.name, Access.TAB)
            order(w, names)
            columns(w, MOVED, "06-reopen-" + p.stem)
    require(hashes(sources) == before, "A column operation changed a ZIP")
    result.update(originals=before, columns=read_prefs(profile)["columns"])


if __name__ == "__main__":
    raise SystemExit(main({"tabs": tabs}))
