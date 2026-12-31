"""Multi-page results on a private desktop. Only the create cases publish new ZIPs.

The extraction case previews collisions, never submits, confirms or retries.
No shell opening, file replacement, source removal or real profile is involved.
"""
from datetime import datetime
from functools import partial
from hashlib import sha256
import time
import zipfile

import win32con as wc
import win32gui

from creation_controls import read_prefs, seed
from workbench import Access, TEXT, archive, launch, main, require, same_archive, until


RESULT = "查看所选结果"
RETRY = "调整并重试未创建的项目"
POLICY = "同名文件 停止并提示"
REPLACE = "核对后替换，仅限本次"
COUNT = 13
VERIFIED, PENDING = "检查通过", "未开始"
UNCHECKED, CANCELLED = "已创建，未完成检查", "已取消创建"


def put(path, data):
    with path.open("xb") as stream:
        stream.write(data)


def stamps(files):
    def stamp(p):
        meta = p.stat()
        return [meta.st_ino, meta.st_mtime_ns, sha256(p.read_bytes()).hexdigest()]
    return {p.name: stamp(p) for p in files}


def tall(w, width=680):
    scale = w.input.scale
    w.input.resize(round(scale * width), round(scale * 1000))
    time.sleep(.18)


def detail(w, entry, path):
    """A neighboring row can be visible too. Require the selected detail and the row."""
    def selected():
        rows = w.ax.snapshot()
        body = [i.name for i in rows if i.role != Access.ENTRY
                and i.name.startswith(entry + "\n") and str(path) in i.name]
        if len(body) == 1 and sum(i.role == Access.ENTRY and i.name == entry for i in rows) == 1:
            found[:] = body
            return True

    found = []
    until(selected, f"Missing selected detail for {entry}")
    return found[0]


def walk(w, count, inspect, frame=None):
    # The list viewport is six rows. Verify page jumps as well as every item.
    for key, index in ((wc.VK_HOME, 0), (wc.VK_NEXT, 6), (wc.VK_NEXT, 12),
                       (wc.VK_PRIOR, 6), (wc.VK_END, count - 1)):
        w.key(key)
        inspect(index)
    for index in range(count):
        w.key(wc.VK_DOWN if index else wc.VK_HOME)
        inspect(index)
        if index in (0, 6, count - 1):
            stem = f"row-{index + 1:02}"
            if frame:
                frame(stem, index)
            else:
                w.shot(stem)


def inspect_item(w, output, state):
    w.button(RESULT, Access.BUTTON)
    w.wait_for("压缩结果")
    tall(w)
    w.wait_for("计划位置  " + str(output))
    w.wait_for("状态  " + state)
    if output.is_file():
        w.wait_for("已生成 1 个文件")
        w.wait_for(output.name, Access.ENTRY)
    else:
        w.absent("查看所选文件位置")
        w.absent(output.name)
    w.shot("item-" + output.stem[:2])
    w.key(wc.VK_ESCAPE)
    tall(w)
    w.wait_for(RESULT, Access.BUTTON)


def report(w, outputs, cancelled, result):
    expected = "已取消" if cancelled else "已完成"
    rows = result["rows"] = {}

    def open_report():
        w.button("详情", Access.BUTTON)
        tall(w)
        w.wait_for(RESULT, Access.BUTTON)
        require(any(i.name.startswith(f"状态  {expected}  ·  ") for i in w.ax.snapshot()),
                f"Task did not finish as {expected}")
        if cancelled:
            w.wait_for(RETRY, Access.BUTTON)
        else:
            w.absent(RETRY)

    def inspect(index):
        output = outputs[index]
        suffix = "   " + output.name
        until(lambda: any(i.role == Access.ENTRY and i.name.endswith(suffix)
                          for i in w.ax.snapshot()), f"Missing row {suffix}")
        entry, = [i.name for i in w.ax.snapshot()
                  if i.role == Access.ENTRY and i.name.endswith(suffix)]
        require(detail(w, entry, output) == entry + "\n" + str(output),
                f"Wrong output path for {entry}")
        state = entry.removesuffix(suffix).removesuffix(" · 有提示")
        require(state in (VERIFIED, PENDING, CANCELLED, UNCHECKED), f"Unexpected state {state}")
        require(output.is_file() == (state in (VERIFIED, UNCHECKED)), f"File mismatch {entry}")
        record = dict(entry=entry, state=state, present=output.is_file())
        require(rows.setdefault(output.name, record) == record, f"Row changed: {entry}")
        return state

    open_report()
    walk(w, len(outputs), inspect)
    states = [rows[p.name]["state"] for p in outputs]
    n, pending = states.count(VERIFIED), states.count(PENDING)
    written = n + states.count(UNCHECKED)
    if cancelled:
        require(n and pending, "Cancellation missed partial progress")
        require(states[n:-pending] in ([], [CANCELLED], [UNCHECKED])
                and states[:n] == [VERIFIED] * n and states[-pending:] == [PENDING] * pending,
                f"Unexpected cancellation boundary {states}")
    else:
        require(n == len(outputs), "Verification was incomplete")
    summary = f"已创建 {written} / {len(outputs)} 个压缩包  ·  检查通过 {n} 个"
    if CANCELLED in states:
        summary += "  ·  1 个取消"
    elif UNCHECKED in states:
        summary += "  ·  1 个未完成检查"
    if pending:
        summary += f"  ·  {pending} 个未开始"
    w.wait_for(summary)
    result.update(summary=summary, task=expected, written=written, verified=n, pending=pending)
    inspect_item(w, outputs[-1], states[-1])
    inspect(len(outputs) - 1)  # Child dismissal must preserve the selection.
    w.key(wc.VK_ESCAPE)
    w.wait_for("详情", Access.BUTTON)
    open_report()
    w.wait_for(summary)
    w.key(wc.VK_HOME)
    inspect(0)
    w.shot("reopened")
    inspect_item(w, outputs[0], states[0])
    inspect(0)
    w.key(wc.VK_END)
    inspect(len(outputs) - 1)
    if not cancelled:
        w.button("重新检查", Access.BUTTON)
        w.wait_for("完整性检查通过。")
        w.wait_for("路径  " + str(outputs[-1]))
        w.wait_for(f"来源任务  分别压缩  ·  {len(outputs)} 个压缩包")
        w.shot("rechecked")
        w.button("查看原任务", Access.BUTTON)
        w.wait_for(summary)
        w.wait_for(f"最近单独复查  {outputs[-1].name}  ·  已完成")
        w.shot("linked")
        result.update(rechecked=outputs[-1].name, linked_to_original=True)


def create(exe, root, out, result, *, cancelled):
    # A long but ordinary path also exercises the full-path detail below a clipped row.
    folder = root / "项目交付清单与分组压缩状态完整核对"
    folder.mkdir()
    sources = [folder / f"{n:02}-项目说明.txt" for n in range(1, (19 if cancelled else COUNT) + 1)]
    for n, source in enumerate(sources):
        put(source, bytes([n]) + TEXT)
    outputs = [p.with_name(p.name + ".zip") for p in sources]
    result["sources"] = before = stamps(sources)
    profile = root / "profile"
    seed(profile, reduceMotion=True)
    with launch(exe, ["--compress-files", *sources], profile, out, result) as w:
        w.button("每个来源单独压缩")
        w.button("开始压缩", Access.BUTTON)
        w.wait_for("按计划创建", Access.BUTTON)
        w.shot("plan")
        require(set(folder.iterdir()) == set(sources) and before == stamps(sources),
                "Plan changed the source set or created output")
        w.button("按计划创建", Access.BUTTON)
        if cancelled:
            # The second publication follows verification of the first. Do not
            # accept completion as a cancellation, or click a stale screen point.
            until(outputs[1].is_file, "Second output never appeared")
            w.button("取消", Access.BUTTON)
        w.wait_for("查看结果", Access.BUTTON)
        retained = [p for p in outputs if p.is_file()]
        result["retained"] = frozen = stamps(retained)
        w.shot("finished")
        compact = [i.name for i in w.ax.snapshot() if i.name.startswith("已创建 ")]
        report(w, outputs, cancelled, result)
        require(compact == [result["summary"]], f"Compact result disagrees with report: {compact}")
        result["compact"] = compact[0]
    require(set(folder.iterdir()) == set(sources + retained)
            and set(root.iterdir()) == {folder, profile}, "Unexpected outputs")
    require(before == stamps(sources) and frozen == stamps(retained), "Source or output changed")
    for p, target in zip(sources, outputs, strict=True):
        if target in retained:
            same_archive(target, {p.name: p.read_bytes()})
    result.update(verifiedBytes=len(retained), sourcesUnchanged=True, outputsUnchanged=True)


def comparison(path, member_size, member_time, existing_size, existing_time):
    """Only report separators may split a detail. Never normalize damaged text."""
    return "\n".join((path.name, f"文件重名   ·   {path}",
                      f"包内    {member_size} B    ·    {member_time}",
                      f"已有    {existing_size} B    ·    {existing_time}"))


def filename_pixels(path, boxes, dpi):
    """Measure foreground in the left-hand title band, not the data columns or subtitle."""
    from collections import Counter
    from itertools import combinations
    from PIL import Image

    scale = dpi / 96
    require(len(boxes) == 6 and scale > 0, "Expected six conflict rows with a real DPI")
    require(all(abs((b[1] - a[1]) / scale - 46) <= 2 and abs(a[0] - b[0]) <= 2
                for a, b in zip(boxes, boxes[1:])), "Conflict rows are not adjacent")
    widths, heights, areas, masks = [], [], [], []
    with Image.open(path) as image:
        require(image.mode == "RGB" and image.format == "PNG", "Expected a lossless RGB frame")
        pixels = image.load()
        for left, top, right, bottom in boxes:
            require(0 <= left < right <= image.width and 0 <= top < bottom <= image.height
                    and abs((bottom - top) / scale - 46) <= 2 and (right - left) / scale >= 100,
                    f"Unexpected row rectangle: {left, top, right, bottom}")
            band = {(x, y): pixels[left + x, top + y]
                    for y in range(round(3 * scale), round(23 * scale))
                    for x in range(round(6 * scale), round(69 * scale))}
            background = Counter(band.values()).most_common(1)[0][0]
            ink = [(x, y) for (x, y), rgb in band.items()
                   if max(abs(a - b) for a, b in zip(rgb, background)) >= 72]
            xs, ys = zip(*ink) if ink else ([0], [0])
            x0, y0 = min(xs), min(ys)
            widths.append(round((max(xs) - x0 + bool(ink)) / scale, 2))
            heights.append(round((max(ys) - y0 + bool(ink)) / scale, 2))
            areas.append(round(len(ink) / scale**2, 2))
            masks.append({(x - x0, y - y0) for x, y in ink})
    distance = round(min(len(a ^ b) for a, b in combinations(masks, 2)) / scale**2, 2)
    return dict(widths=widths, heights=heights, areas=areas, minDifference=distance,
                passed=(min(widths) >= 24 and min(heights) >= 7 and min(areas) >= 40
                        and distance >= 3))


def inspect_frame(w, result, stem, names, selected, *, plan=False):
    """Map UIA client rectangles to our owned PrintWindow frame, never to a screen grab."""
    shot = w.shot(stem)
    window = w.app.info(w.hwnd)
    cx, cy = win32gui.ClientToScreen(w.hwnd, (0, 0))
    dx, dy = cx - window["rect"][0], cy - window["rect"][1]
    _, _, width, height = shot["client"]
    dpi = window["dpi"]
    controls = w.ax.snapshot()
    rows = sorted([item for item in controls if item.role == Access.ENTRY and item.name in names],
                  key=lambda item: item.rect[1])
    buttons = [item for item in controls if item.role == Access.BUTTON]
    record = dict(dpi=dpi, clientWidth=round(width * 96 / dpi, 2),
                  frame=shot["sha256"], origin=[dx, dy], names=[i.name for i in rows],
                  boxes=[[x + dx, y + dy, r + dx, b + dy] for x, y, r, b in (i.rect for i in rows)],
                  buttons=[[i.name, i.rect] for i in buttons])
    result.setdefault("layout", {})[stem] = record
    require(record["names"] == names and selected in shot["focused"], "Missing or unfocused row")
    require(all(0 <= x < r <= width and 0 <= y < b <= height for x, y, r, b in
                (item.rect for item in rows)), "List outside client area")
    footer = "按计划创建" if plan else "关闭"
    require(any(i.name == footer and 0 <= i.rect[0] < i.rect[2] <= width
                and rows[-1].rect[3] <= i.rect[1] < i.rect[3] <= height for i in buttons),
            "Footer action clipped or overlapping list")
    record["rowWidth"] = round((rows[0].rect[2] - rows[0].rect[0]) * 96 / dpi, 2)
    if not plan:
        record["ink"] = filename_pixels(w.out / shot["image"], record["boxes"], dpi)
    return record


def narrow_widths(w, result, frame):
    # A standard non-activating resize can be clamped by the application. Record
    # the actual client area twice instead of assuming the requested width won.
    probes = result["widths"] = []
    for requested in (520, 480):
        tall(w, requested)
        item = frame(f"requested-{requested}", 0)
        probes.append(dict(requested=requested, actual=item["clientWidth"], row=item["rowWidth"]))
    observed = min(p["actual"] for p in probes)
    result.update(smallestObserved=observed, below548=observed < 548,
                  clamped=all(p["actual"] > p["requested"] + 1 for p in probes))
    require(result["below548"] or (result["clamped"] and
            abs(probes[0]["actual"] - probes[1]["actual"]) <= 1), "Unexpected resize response")


def compact(exe, root, out, result):
    """The creation shell has a different minimum. Review the plan without accepting."""
    profile = root / "profile"
    seed(profile, reduceMotion=True)
    files = [root / f"{n:02}.txt" for n in range(1, COUNT + 1)]
    for n, path in enumerate(files):
        put(path, bytes([n]) + TEXT)
    before = stamps(files)
    targets = [p.with_suffix(".txt.zip") for p in files]
    with launch(exe, ["--compress-files", *files], profile, out, result) as w:
        w.button("每个来源单独压缩")
        w.button("开始压缩", Access.BUTTON)
        w.wait_for("按计划创建", Access.BUTTON)
        w.key(wc.VK_HOME)

        def frame(stem, index):
            first = max(0, index - 5)
            detail(w, targets[index].name, targets[index])
            return inspect_frame(w, result, stem, [p.name for p in targets[first:first + 6]],
                                 targets[index].name, plan=True)

        narrow_widths(w, result, frame)
        w.key(wc.VK_NEXT)
        frame("page-2", 6)
        w.key(wc.VK_END)
        frame("last", COUNT - 1)
        w.key(wc.VK_ESCAPE)
        w.wait_for("开始压缩", Access.BUTTON)
        w.absent("按计划创建")
        w.shot("back")
    require(set(root.iterdir()) == {profile, *files} and stamps(files) == before,
            "Read-only plan changed files")
    result.update(planOnly=True, unchanged=True)
    require(result["below548"], "Creation plan could not reach a narrow client area")


def conflicts(exe, root, out, result, *, narrow=False):
    profile = root / "profile"
    seed(profile, sameFolder=True, overwrite="error", reduceMotion=True, deepExtract=False,
         openAfter=False, closeAfter=False)
    sample = root / "deck.zip"
    target = root / sample.stem
    target.mkdir()
    data = {f"{n:02}.txt": b"a" * (40 + n) for n in range(1, COUNT + 1)}
    put(sample, archive(data))
    files = [target / name for name in data]
    for n, file in enumerate(files, 1):
        put(file, b"b" * (90 + n))
    result["original"] = frozen = stamps([sample, *files])
    with zipfile.ZipFile(sample) as z:
        dates = {i.filename: str(datetime(*i.date_time)) for i in z.infolist()}
    rows = result["details"] = {}
    expected = {}

    def unchanged():
        require(set(root.iterdir()) == {profile, sample, target}
                and set(target.iterdir()) == set(files) and frozen == stamps([sample, *files]),
                "Preview changed a file or created output")

    def inspect(index):
        path = files[index]
        text = detail(w, path.name, path)
        require(rows.setdefault(path.name, text) == text, "Details changed when reselected")
        meta = path.stat()
        existing = datetime.fromtimestamp(meta.st_mtime_ns // 10**9)
        expected[path.name] = comparison(path, len(data[path.name]), dates[path.name],
                                         meta.st_size, existing)

    def frame(stem, index):
        first = max(0, index - 5)
        return inspect_frame(w, result, stem, [p.name for p in files[first:first + 6]],
                             files[index].name)

    def preview():
        w.button("查看同名文件", Access.BUTTON)
        w.wait_for("同名文件核对")
        w.wait_for(f"共 {COUNT} 项冲突。选择条目可核对完整位置、大小和时间。")
        w.absent("确认替换")

    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for(files[0].name, Access.ENTRY)
        tall(w, 1080)
        w.button("解压到", Access.BUTTON)
        w.wait_for("预计位置  " + str(target))
        w.wait_for(POLICY)
        preview()
        inspect(0)
        frame("first-view", 0)
        if narrow:
            narrow_widths(w, result, frame)
        walk(w, COUNT, inspect, frame)
        if narrow:
            tall(w, 1080)
        w.key(wc.VK_ESCAPE)
        w.wait_for(POLICY)
        unchanged()
        # Review the transient policy only. Neither extraction nor replacement is submitted.
        w.button(POLICY)
        w.button(REPLACE, Access.MENU)
        preview()
        inspect(0)
        w.key(wc.VK_END)
        inspect(COUNT - 1)
        frame("preview-only", COUNT - 1)
        w.key(wc.VK_ESCAPE)
        w.wait_for("同名文件 " + REPLACE)
        w.key(wc.VK_ESCAPE)
        w.button("解压到", Access.BUTTON)
        w.wait_for(POLICY)
        w.wait_for("预计位置  " + str(target))
        w.shot("reopened")
        w.key(wc.VK_ESCAPE)
    unchanged()
    require(read_prefs(profile)["overwrite"] == "error", "Temporary replacement choice persisted")
    same_archive(sample, data)
    result.update(unchanged=True, previewOnly=True, transientPolicyDiscarded=True)
    result["malformed"] = [name for name, text in rows.items() if "\ufffd" in text]
    result["misformatted"] = [p.name for p in files if rows.get(p.name) != expected[p.name]]
    require(not result["malformed"], "Replacement character in the selected conflict detail")
    require(not result["misformatted"], "Expected four exact lines for every conflict detail")
    result["badLabels"] = [key for key, v in result["layout"].items() if not v["ink"]["passed"]]
    require(not result["badLabels"], "Blank, truncated or indistinguishable visible filenames")


if __name__ == "__main__":
    raise SystemExit(main({"created": partial(create, cancelled=False),
                           "cancelled": partial(create, cancelled=True), "conflicts": conflicts,
                           "narrow": partial(conflicts, narrow=True), "compact": compact}))
