"""Time the same thumbnails in one or two trusted native x64 portable builds.

A private HWND, PNG pixel matches and JobObject accounting are used here.
PrintWindow provides an upper observation bound, not a presented frame time.
Only deterministic, unencrypted, ordinary ZIP files are generated.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import time
import zipfile

import win32gui

from benchmark import binding
from host import SCRIPTS, digest, ms, require, temporary_data
from metrics import competing_compilers, distribution, job_memory, platform_info
from preview import near, png
from workbench import Access, launch, until


METHODS = {"store": zipfile.ZIP_STORED, "deflate": zipfile.ZIP_DEFLATED}
COUNT = 124
FIRST = "000-标记.png"
DATA = {f"{i:03d}-标记.png": ((31 + 71*i) % 186 + 34, (13 + 53*i) % 137 + 33,
                              (107 + 29*i) % 166 + 35) for i in range(COUNT)}
MEASURES = ("first_ms", "complete_ms", "process_starts", "job_cpu_ms",
            "private_ws_after", "final_probe_ms")


def sample(root, method):
    path = root / f"预览-{method}.zip"
    with zipfile.ZipFile(path, "x") as z:
        for name, color in DATA.items():
            info = zipfile.ZipInfo(name, date_time=(2025, 8, 18, 9, 30, 0))
            z.writestr(info, png(160, 96, color), compress_type=METHODS[method], compresslevel=6)
    with zipfile.ZipFile(path) as z:
        require(z.namelist() == list(DATA) and z.testzip() is None, "Invalid input")
        require(all(i.compress_type == METHODS[method] and not i.flag_bits & 1
                    for i in z.infolist()), "Unexpected archive method")
    return path


def package(exe):
    exe = exe.resolve(strict=True)
    require(exe.name == "qing-zip.exe", "Expected native GUI executable")
    required = (SCRIPTS / "native-payload.txt").read_text(encoding="utf-8").splitlines()
    require(all((exe.parent / name).is_file() for name in required), "Incomplete portable build")
    return binding(exe)


def plan(keys, rounds):
    """Always exclude a separate calibration per build and method."""
    order = tuple(keys)
    for i in range(rounds + 1):
        for method in METHODS:
            for key in order if i % 2 == 1 else reversed(order):
                yield i, method, key


def anchors(items, scale, client_h, origin):
    """Take the centers of all fully visible image areas, excluding edge crops."""
    points = {}
    for item in items:
        if item.role != Access.ENTRY or item.name not in DATA:
            continue
        l, t, r, b = item.rect
        if (b - t) / scale < 100 or b > client_h - 40*scale:
            continue
        x = round((l+r)/2 + origin[0])
        y = round(t + .39*(b-t) + origin[1])
        require(item.name not in points, "Duplicate thumbnail entry")
        points[item.name] = [x, y]
    return points


def geometry(w):
    left, top, _, _ = win32gui.GetWindowRect(w.hwnd)
    x, y = win32gui.ClientToScreen(w.hwnd, (0, 0))
    _, _, _, h = win32gui.GetClientRect(w.hwnd)
    return anchors(w.ax.snapshot(), w.input.scale, h, (x-left, y-top))


def pixels(image, points):
    return sum(near(image.getpixel(tuple(xy)), DATA[name]) for name, xy in points.items())


def await_complete(w, row, start, points):
    observations = row["observations"] = []
    while time.perf_counter() - start < 30:
        probe = time.perf_counter()
        image = w.app.capture(w.hwnd)
        observed = time.perf_counter()
        upper = round(1000 * (observed - start), 3)
        probe_ms = round(1000 * (observed - probe), 3)
        n = pixels(image, points)
        observations.append([upper, n, probe_ms])
        if n and "first_ms" not in row:
            row.update(first_ms=upper, first_after_ms=observations[-2][0]
                       if len(observations) > 1 else 0)
        if n == len(points):
            row.update(complete_ms=upper, complete_after_ms=observations[-2][0]
                       if len(observations) > 1 else 0, final_probe_ms=probe_ms)
            return image
        time.sleep(.012)
    raise TimeoutError("Not every fully visible thumbnail had the expected color")


def settled(app):
    """Account for possible final batches serving the partially visible row."""
    deadline = time.perf_counter() + 6
    stable = None
    previous = None
    while time.perf_counter() < deadline:
        record = app.accounting()
        current = record["TotalProcesses"]
        if previous != current or app.pids() != [app.pid]:
            stable, previous = None, current
        elif stable is None:
            stable = time.perf_counter()
        elif time.perf_counter() - stable >= .24:
            return record
        time.sleep(.02)
    raise TimeoutError("Thumbnail workers did not settle")


def measures(before, after):
    starts = after["TotalProcesses"] - before["TotalProcesses"]
    cpu = sum(after[k] - before[k] for k in ("TotalKernelTime", "TotalUserTime"))
    require(starts >= 0 and cpu >= 0, "Job counters moved backwards")
    return dict(process_starts=starts, job_cpu_ms=cpu/10_000)


def trial(exe, archive, out, row, expected):
    name = "{}-{}-{:02d}".format(row["role"], row["method"], row["round"])
    root = archive.parent / name
    with launch(exe, [archive], root, out, row) as w:
        w.wait_for(FIRST, Access.ENTRY)
        w.wait_for("按名称排序", Access.BUTTON)
        w.button("列表和视图设置", Access.BUTTON)
        x, y = w.ax.point("大图标", Access.MENU)
        until(lambda: w.app.pids() == [w.app.pid], "Archive listing workers still active")
        if expected:
            require(not pixels(w.app.capture(w.hwnd), expected),
                    "A sample point already matched before switching views")
        row["compilers_initial"] = competing_compilers()
        before = row["before"] = w.app.accounting()
        start = w.input.click(x, y)
        if expected is None:
            # Only the initial calibration asks UIA for the layout mid-load.
            until(lambda: len(geometry(w)) >= 12, "Not enough visible thumbnails")
            expected = geometry(w)
            require(FIRST in expected and len(expected) >= 12, "Wrong first thumbnail")
        image = await_complete(w, row, start, expected)
        after = row["after"] = settled(w.app)
        row.update(measures(before, after))
        row["observation_end_ms"] = ms(start)
        row["compilers_final"] = competing_compilers()
        row["memory_after"] = job_memory(w.app)
        row["private_ws_after"] = row["memory_after"]["private_ws_bytes"]
        final = geometry(w)
        require(final == expected, "Grid coordinates or visible entries changed")
        require(pixels(w.app.capture(w.hwnd), final) == len(final), "Late image replacement")
        target = out / (name + ".png")
        image.save(target)
        row.update(frame=target.name, frame_sha256=digest(target), anchors=final)
    return final


def summary(report):
    keys = tuple(report["builds"])
    require(1 <= report["rounds"] <= 100 and keys in (("baseline",), ("baseline", "candidate")),
            "Expected complete native build identities and positive sample counts")
    rows = report["trials"]
    expected = list(plan(keys, report["rounds"]))
    actual = [(t["round"], t["method"], t["role"]) for t in rows]
    require(actual == expected, "Missing, reordered or duplicate trials")
    groups = {}
    for method in METHODS:
        for key in keys:
            subset = [r for r in rows if r["method"] == method and r["role"] == key
                      and r["round"] > 0]
            groups[key + "/" + method] = {
                **{m: distribution(r[m] for r in subset) for m in MEASURES},
                "compiler_samples": sum(bool(r["compilers_initial"] or r["compilers_final"])
                                        for r in subset),
            }
    return groups


def audit(path, report):
    from PIL import Image

    layout, geometry_key = None, None
    desktops, pictures = set(), set()
    require(report["complete"], "Run did not finish")
    require(report["summary"] == summary(report), "Summary differs from raw observations")
    for row in report["trials"]:
        run, = row["runs"]
        require(run["exit"] == 0 and not run.get("forced_cleanup") and
                run["children_after_grace"] == [] and not run["webview_instrumented"]
                and run["desktop"] not in desktops, "Incomplete private desktop run")
        desktops.add(run["desktop"])
        current = {k: run["window"][k] for k in ("dpi", "hz", "client", "monitor")}
        geometry_key = geometry_key or current
        require(current == geometry_key, "Changed display configuration")
        points = row["anchors"]
        layout = layout or points
        require(layout == points and len(points) >= 12 and FIRST in points,
                "Mismatched grid geometry")
        observed = row["observations"]
        require(observed and observed == sorted(observed) and
                all(0 <= n <= len(points) and elapsed >= delay >= 0 for elapsed, n, delay in observed)
                and observed[-1] == [row["complete_ms"], len(points), row["final_probe_ms"]]
                and all(n < len(points) for _, n, _ in observed[:-1])
                and row["complete_ms"] <= row["observation_end_ms"]
                and row["first_ms"] == next(elapsed for elapsed, n, _ in observed if n),
                "Inconsistent observation")
        for name, value in measures(row["before"], row["after"]).items():
            require(row[name] == value, "Inconsistent accounting")
        require(row["memory_after"]["private_ws_bytes"] == row["private_ws_after"],
                "Inconsistent memory")
        name = row["frame"]
        require(Path(name).name == name and name not in pictures and
                digest(path / name) == row["frame_sha256"], "Unexpected PNG")
        pictures.add(name)
        with Image.open(path / name) as frame:
            require(frame.format == "PNG" and frame.mode == "RGB" and
                    pixels(frame, points) == len(points), "Unexpected pixels")
    require(pictures == {p.name for p in path.glob("*.png")}, "Incomplete PNG inventory")


def run(out, builds, rounds):
    out.mkdir(parents=True, exist_ok=False)
    report = dict(start_utc=datetime.now(timezone.utc).isoformat(), platform=platform_info(),
                  builds={k: package(v) for k, v in builds.items()}, rounds=rounds, trials=[],
                  complete=False)
    if "candidate" in builds:
        require(report["builds"]["baseline"]["sha256"] != report["builds"]["candidate"]["sha256"],
                "The comparison requires two different builds")
    receipt = out / "preview-grid.json"

    def save():
        receipt.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")

    with temporary_data() as root:
        archives = {method: sample(root, method) for method in METHODS}
        report["archives"] = expected = {k: digest(p) for k, p in archives.items()}
        positions = None
        for rep, method, role in plan(builds, rounds):
            record = dict(round=rep, method=method, role=role)
            report["trials"].append(record)
            try:
                layout = trial(builds[role], archives[method], out, record, positions)
                positions = positions or layout
                require(layout == positions and digest(archives[method]) == expected[method],
                        "Archive or geometry changed")
                print(rep, method, role, len(layout), record["first_ms"],
                      record["complete_ms"], record["process_starts"], flush=True)
            finally:
                save()
    require(report["builds"] == {k: package(v) for k, v in builds.items()}, "Build changed")
    require(report["platform"] == platform_info(), "Machine or display configuration changed")
    report.update(summary=summary(report), complete=True)
    audit(out, report)
    save()
    return receipt


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--rounds", type=int, default=7)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--audit", type=Path, help="Recheck a completed JSON file without running apps")
    args = parser.parse_args()
    if args.audit:
        if args.baseline or args.candidate or args.out:
            parser.error("--audit takes only the receipt")
        receipt = args.audit.resolve(strict=True)
    else:
        if not args.baseline or not args.out or not 1 <= args.rounds <= 100:
            parser.error("Provide --baseline, --out, and 1 to 100 rounds")
        builds = {"baseline": args.baseline.resolve(strict=True)}
        if args.candidate:
            builds["candidate"] = args.candidate.resolve(strict=True)
        receipt = run(args.out.resolve(), builds, args.rounds)
    report = json.loads(receipt.read_text(encoding="utf-8"))
    audit(receipt.parent, report)
    print(receipt.name, digest(receipt), json.dumps(report["summary"], ensure_ascii=False))


if __name__ == "__main__":
    main()
