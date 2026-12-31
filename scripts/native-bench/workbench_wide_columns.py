"""Check the very first resize of a fitted archive table on a wide monitor.

Each case starts with its own temporary profile. Only the private window is
moved (NOACTIVATE) and receives client messages. All measurements are UIA
physical pixels, independent of screenshots and persisted preferences.
"""
from functools import partial

from browser import drag, hashes, only, zip_file
from host import display_modes
from workbench import Access, ROOT, launch, main, require, same_archive
from workbench_monitors import move

WIDTH, HEIGHT = 3300, 1200
COLUMNS = ("名称", "压缩后", "大小", "类型", "修改日期")


def headers(w):
    rows = [i for i in w.ax.snapshot() if i.role == Access.BUTTON]
    result = {}
    for column in COLUMNS:
        matches = [i.rect for i in rows if i.name == f"按{column}排序"]
        require(len(matches) == 1, f"Missing or ambiguous column: {column}")
        left, top, right, bottom = matches[0]
        require(0 <= left < right <= WIDTH and 0 <= top < bottom <= HEIGHT,
                f"Clipped header: {column} {matches[0]}")
        result[column] = matches[0]
    return result


def resize(column, exe, root, out, result):
    require(root.is_relative_to((ROOT / "evidence").resolve()) and not any(root.iterdir())
            and exe.is_relative_to(ROOT) and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Expected an isolated native fixture under evidence")
    displays = display_modes()
    primary = next(d for d in displays if d["Flags"] & 1)
    contents = {f"青栀设计 · 第 {i:02d} 期 · 制作记录与校对意见.txt":
                ("交付说明\n" * (i * 13)).encode() for i in range(1, 13)}
    sample = zip_file(root, "设计资料.zip", contents)
    profile = root / "profile"
    result.update(column=column, positions=[], originals=hashes([sample]))
    with launch(exe, [sample], profile, out, result) as w:
        require(w.app.profile == profile and w.record["desktop"].startswith("QzBench"),
                "Expected a private desktop and profile")
        w.wait_for(next(iter(contents)), Access.ENTRY)
        move(w, primary, WIDTH, HEIGHT, result, "wide")
        scale = w.input.scale
        window = w.app.info(w.hwnd)
        require(window["client"][2:] == (WIDTH, HEIGHT) and WIDTH / scale >= 1900,
                "This test requires a sufficiently wide physical display at the current DPI")
        only(w, *contents)
        w.shot("01-fitted")
        before = headers(w)
        _, top, right, bottom = before[column]
        x, y = round(right - 4 * scale), round((top + bottom) / 2)
        # Four logical pixels clear the drag threshold and make a missed drag
        # distinguishable from rounding at fractional DPI.
        travel = round(4 * scale)
        drag(w, (x, y), (x - travel, y))
        w.shot("02-resized")
        after = headers(w)
        only(w, *contents)
        require(w.app.info(w.hwnd) == window, "Window geometry or monitor changed during drag")
    require(display_modes() == displays and hashes([sample]) == result["originals"]
            and set(root.iterdir()) == {sample, profile}, "Display, source or output changed")
    same_archive(sample, contents)
    delta = {key: [after[key][k] - before[key][k] for k in (0, 2)] for key in COLUMNS}
    fitted = (before["名称"][2] - before["名称"][0]) / scale
    result.update(scale=scale, drag_px=-travel, before=before, after=after,
                  edge_delta_px=delta, fitted_name_dip=fitted, source_unchanged=True)
    index = COLUMNS.index(column)
    for i, key in enumerate(COLUMNS):
        expected = [-travel if i > index else 0, -travel if i >= index else 0]
        require(all(abs(a - b) <= 1 for a, b in zip(delta[key], expected)),
                f"Dragging {column} moved {key} edges by {delta[key]} px, expected {expected}")
    require(180 - 1 / scale <= fitted <= 800 + 1 / scale, "Fitted name exceeds resize bounds")


if __name__ == "__main__":
    raise SystemExit(main({"name": partial(resize, "名称"), "packed": partial(resize, "压缩后")}))
