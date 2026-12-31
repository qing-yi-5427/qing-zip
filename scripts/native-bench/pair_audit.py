"""Recheck private desktop, window, schedule and original captures offline."""
from pathlib import Path
import re

from PIL import Image, ImageStat

from host import digest, require
from native_pair import check_json, instant, packages, pairs, sources
from pair_probe import number


def geometry(window):
    left, top, right, bottom = window["rect"]
    width, height = right-left, bottom-top
    x, y, w, h = window["client"]
    require((x, y) == (0, 0) and 0 < w <= width and 0 < h <= height and
            window["dpi"] > 0 and window["hz"] > 0 and window["window_class"] == "Zed::Window",
            "Invalid native window")
    return (width, height, w, h, window["dpi"], window["hz"], window["monitor"])


def point(window, xy):
    x, y = xy
    scale = window["dpi"] / 96
    require(number(x) and number(y) and 0 <= round(x*scale) < window["client"][2] and
            0 <= round(y*scale) < window["client"][3], "Action is outside client area")


def session(row, desktops, platform):
    run, = row["runs"]
    duration = (instant(row["ended_utc"]) - instant(row["started_utc"])).total_seconds()*1000
    require(type(run["pid"]) is int and run["pid"] > 0 and run["exit"] == 0 and
            not run.get("forced_cleanup") and not run.get("secondary") and
            not run["children_after_grace"] and run["webview_instrumented"] is False and
            run["accounting"]["ActiveProcesses"] == 0 and run["peak_job_commit"] > 0 and
            re.fullmatch("QzBench[0-9a-f]{32}", run["desktop"]) and run["desktop"] not in desktops and
            0 < run["lifetime_ms"] <= run["tree_cleanup_ms"] <= duration + 5,
            "Unexpected private Job, desktop reuse or lifetime")
    desktops.add(run["desktop"])
    window = run["window"]
    require(geometry(window) == geometry(row["endWindow"]) and
            any(m["Device"] == window["monitor"] and m["hz"] == window["hz"]
                for m in platform["displays"]), "Unstable display or window")
    return run


def capture(folder, directory, window, shot):
    file = directory / shot["image"]
    require(Path(shot["image"]).name == shot["image"] and
            file.resolve(strict=True).is_relative_to(folder.resolve()) and
            digest(file) == shot["sha256"] and shot["client"] == window["client"] and
            shot["controls"] > 0 and isinstance(shot["focused"], list),
            "Unexpected screenshot or client size")
    with Image.open(file) as image:
        require(image.format == "PNG" and image.mode == "RGB" and
                image.size == geometry(window)[:2], "Unexpected full-window capture")
        image.verify()
    with Image.open(file) as image:
        require(max(ImageStat.Stat(image).stddev) > 4, "Blank capture")
    return file


def header(report):
    return {k: v for k, v in report.items()
            if k not in ("plan_sha256", "complete", "trials", "summary", "end_utc")}


def audit(folder, report, modules, validate, pins=None):
    """Verify the planned trials and require a one-to-one PNG inventory."""
    require(report["complete"] is True and "error" not in report and
            report["scripts"] == sources(modules), "Incomplete receipt or source drift")
    check_json(folder / "plan.json", header(report), report["plan_sha256"])
    packages(folder, report["builds"], pins)
    platform = report["platform"]
    require(all(platform[k] for k in ("os", "python", "cpu", "logical_cores", "graphics", "displays")),
            "Incomplete device description")
    previous = instant(report["start_utc"])
    desktops, pictures = set(), set()
    size = None
    for group in pairs(report):
        for row in group:
            require(previous <= instant(row["started_utc"]) and
                    row["status"] == "passed" and "error" not in row and
                    row["sha256"] == report["builds"][row["role"]]["sha256"] and
                    row["archive"] == report["archive"] and
                    row["preferences"] == report["preferences"] and
                    all(isinstance(row[k], list) for k in ("compilersBefore", "compilersAfter")),
                    "Trial chronology, image, settings, archive or compiler evidence changed")
            previous = instant(row["ended_utc"])
            directory = folder / f"{row['round']:03}-{row['role']}"
            raw = {k: v for k, v in row.items() if k != "case_sha256"}
            check_json(directory / "case.json", dict(plan=report["plan_sha256"], trial=raw),
                       row["case_sha256"])
            run = session(row, desktops, platform)
            size = size or geometry(run["window"])
            require(size == geometry(run["window"]), "Paired geometry changed")
            expected = validate(report, row, run)
            shots = run["captures"]
            require([s["image"] for s in shots] == expected, "Missing or reordered captures")
            for shot in shots:
                pictures.add(capture(folder, directory, run["window"], shot))
    require(previous <= instant(report["end_utc"]) and pictures == set(folder.rglob("*.png")),
            "Invalid ending time or unexpected screenshot")
