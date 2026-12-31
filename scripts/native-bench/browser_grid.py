"""Read only tile geometry, UIA selection and the corresponding private-window PNG."""


def check_grid(w, last, *, descending=False):
    """Compare the 100k ZIP order with each tile and the actual captured pixels."""
    import re

    from PIL import Image
    import win32gui
    from benchmark import SIZES
    from workbench import Access, require
    from workbench_list_focus import inspect_selection

    shot = w.record["captures"][-1]
    items = w.ax.snapshot()

    def grid(snapshot):
        return sorted((i for i in snapshot if i.role == Access.ENTRY),
                      key=lambda i: (i.rect[1], i.rect[0]))

    def center_y(label):
        (button,) = [i for i in items if i.role == Access.BUTTON and i.name == label]
        return (button.rect[1] + button.rect[3]) / 2

    tiles = grid(items)
    observed = dict(descending=descending, tiles=[(i.name, i.rect) for i in tiles])
    w.record.setdefault("grids", {})[shot["image"]] = observed
    require(tiles and shot["focused"] == [last] and [i.name for i in tiles if i.focus] == [last],
            f"Missing grid or shifted focus at {shot['image']}")
    (size,) = [int(m[1]) for i in items if (m := re.fullmatch(r"图标大小 (\d+) 像素", i.name))]
    scale = w.input.scale
    # Both controls are centered in the content area. Account for the
    # inward-facing 1 DIP border of each bar before allowing pixel rounding.
    # A clipped first/last row is legal.
    top = center_y("列表和视图设置") + (47 + 1) / 2 * scale
    bottom = center_y("选中项的更多操作") - (44 + 1) / 2 * scale
    x0, y0, right, _ = tiles[0].rect
    span = shot["client"][2] - x0 - 12 * scale
    gap = 4 * scale
    height = size * scale
    require(80 <= size <= 256 and bottom > top and right > x0 and span > 0, "Invalid grid")
    columns = round(span / (right - x0 + gap))
    require(columns >= 1 and columns * height <= span + 2 < (columns + 1) * height + 4,
            f"Wrong column count for {size} DIP, {span} px, {columns} columns")
    width = span / columns
    # Each edge is rounded in DIP by layout and again in physical pixels
    # when the UIA rectangle is read. Compare both position and actual gaps.
    tolerance = scale + 1
    observed.update(size=size, columns=columns, viewport=[top, bottom],
                    max_error=0, tolerance=tolerance)
    total = SIZES["large"]
    start = 0 if descending else total - len(tiles)
    stop = start + len(tiles)
    require(start % columns == 0 and (stop == total or stop % columns == 0),
            f"Incomplete interior row, {start}..{stop} at {columns} columns")
    require(y0 <= top + gap + 2 and tiles[-1].rect[3] >= bottom - gap - 2,
            "Empty band at a viewport edge")

    # Capture uses PrintWindow on the owned HWND, UIA uses client coordinates.
    info = w.app.info(w.hwnd)
    left, upper, right, lower = info["rect"]
    cx, cy = win32gui.ClientToScreen(w.hwnd, (0, 0))
    dx, dy = cx - left, cy - upper
    contrasts = observed["icon_contrast"] = {}
    with Image.open(w.out / shot["image"]) as image:
        require(image.size == (right-left, lower-upper), "Window changed size after capture")
        for offset, tile in enumerate(tiles):
            n = total-1-offset if descending else start+offset
            require(tile.name == f"B{n:06d}-项目记录.txt", f"Unexpected member {tile.name} at {n}")
            row, col = divmod(offset, columns)
            x, y = x0 + width*col, y0 + height*row
            expected = (x, y, x + width - gap, y + height - 2*gap)
            error = max(abs(a-b) for a, b in zip(tile.rect, expected))
            observed["max_error"] = max(observed["max_error"], error)
            require(error <= tolerance,
                    f"{tile.name} geometry {tile.rect}, expected {expected}")
            l, t, r, b = tile.rect
            if col:
                require(abs(l - tiles[offset-1].rect[2] - gap) <= tolerance,
                        f"Horizontal gap before {tile.name}")
            if row:
                require(abs(t - tiles[offset-columns].rect[3] - 2*gap) <= tolerance,
                        f"Vertical gap before {tile.name}")
            if t < top or b > bottom:
                continue
            # A tile can exist in UIA but be unpainted. Inspect the middle
            # of the document glyph, away from the checkbox, outline and text.
            mx = dx + (l+r)/2
            my = dy + (t+b)/2 - (11 if size < 112 else 12.5)*scale
            half = round(min(height*.18, 36*scale))
            box = (round(mx)-half, round(my)-half, round(mx)+half, round(my)+half)
            require(0 <= box[0] < box[2] <= image.width and 0 <= box[1] < box[3] <= image.height,
                    f"Tile outside the owned capture: {tile.name}")
            lo, hi = image.crop(box).convert("L").getextrema()
            contrasts[tile.name] = hi-lo
            require(hi-lo >= 20, f"Blank icon center in {tile.name}, contrast={hi-lo}")
    require(last in contrasts, "Selected tile is not fully in view")
    expected = {i.name: i.name == last for i in tiles}
    require(inspect_selection(w, expected) == expected, "Selection drifted during reflow")
    require(grid(w.ax.snapshot()) == tiles, "Grid changed during the observation")
