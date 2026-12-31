"""Offline validation of the trusted 0.18.0 / native stable-idle experiment."""
from __future__ import annotations

import math
import re

import benchmark
from classic_diagnostics import count_overlap, gui_values
from classic_inputs import BASE, GUI, primary
from classic_session import session_span
from host import digest, require
from idle_signals import FLUSH_SAMPLES, SECONDS, SETTLE
from metrics import distribution, validate_tree
from native_pair import ROLES, measurements
from sensitivity import instant, span
from verify import count_text, validate_capture, validate_observation


CASES = ("home", "large")
# Reviewed, private, AB21 calibration images. Never accept a new in-run
# screenshot as its own reference for an empty home or loaded 100k archive.
TEMPLATES = {
    ("home", "baseline"): "f7e8d4218c5793ef6efdf8096912ab414e08620b33cb9cb9fa55514001da3c49",
    ("home", "candidate"): "821f62a696a8673281461faef8e08015f5372f386997c338a4ce1b614b4381d5",
    ("large", "baseline"): "e689b55a7fbaa1b64fd5bbd8b77fae56af97abef71b9aeaa510127fe3b97e4f1",
    ("large", "candidate"): "a551161cf73d332a246426fc7472d5adbf8561474503935e1953fe1582a4ea6e",
}


def template(case, role):
    path = BASE / "ab21-classic-02" / ("gui-01-" + case) / f"{case}-00-calibration-{role}.png"
    return validate_capture(path, TEMPLATES[case, role])


def schedule(cases, rounds):
    require(cases and len(set(cases)) == len(cases) and set(cases) <= set(CASES),
            "Only distinct home and large cases are allowed")
    require(type(rounds) is int and rounds in (1, 2, 4, 6, 8, 10),
            "Use one diagnostic pair or two to ten balanced rounds")
    for case in cases:
        for rep in range(1, rounds+1):
            for role in ROLES if rep % 2 else reversed(ROLES):
                yield dict(case=case, rep=rep, build=role, phase="fresh",
                           name=f"{case}-{rep:02d}-{role}")


def window(view, role, monitor):
    expected = "Tauri Window" if role == "baseline" else "Zed::Window"
    require(view["client"] == [0, 0, 1650, 1200] and view["dpi"] == 144
            and view["monitor"] == monitor and view["hz"] == 160
            and view["window_class"] == expected, "Uncalibrated private window")


def pixels(row, reference, image):
    role, case = row["build"], row["case"]
    home = role if case == "home" else None
    rect = row["window"]["rect"]
    require(image.size == reference.size == (rect[2]-rect[0], rect[3]-rect[1]),
            "Unexpected window extent")
    crop = benchmark.signal_crop(reference, home)
    difference = benchmark.visual_difference(image, crop, home)
    require(difference < .7, "Home controls or list labels did not match AB21 calibration")
    result = dict(signal_difference=difference)
    if case == "large":
        masks = [count_text(im, role, row["window"]) for im in (image, reference)]
        result["count"] = count_overlap(*masks)
        require(result["count"]["accepted"], "100k count changed")
    return result


def flush_mode(probe, desktop):
    waits, status = probe["waits_ms"], probe["hresults"]
    require(probe["desktop"] == desktop and len(waits) == FLUSH_SAMPLES
            and all(type(v) in (int, float) and math.isfinite(v) and v >= 0 for v in waits)
            and sum(waits) <= probe["end_ms"] - probe["start_ms"] + .002,
            "Missing or inconsistent DwmFlush clock")
    require(len(status) == len(waits) and all(type(hr) is int for hr in status),
            "Missing DwmFlush result")
    if any(status):
        return "clock-unavailable"
    # Bins describe observed waits only. They neither identify a monitor
    # nor prove GPUI's own DwmFlush, presentation, or effective refresh rate.
    values = waits[1:]
    if sum(175 <= t <= 350 for t in values) >= 6:
        return "250ms-like"
    if sum(1 <= t <= 35 for t in values) >= 6:
        return "refresh-like"
    if sum(t < 1 for t in values) >= 6:
        return "early-return"
    return "mixed"


def deltas(series, keys):
    for key in keys:
        values = [item[key] for item in series]
        require(all(type(v) is int and v >= 0 for v in values)
                and values == sorted(values), f"Regressing {key} clock")
    return {key: series[-1][key]-series[0][key] for key in keys}


def timeline(row):
    idle, points = row["idle"], row["points"]
    require(len(points) == SECONDS+1 and SECONDS-.001 <= idle["seconds"] < SECONDS+.5,
            "Missing 1 Hz samples or truncated 30 second interval")
    start, end = idle["start_ms"], idle["end_ms"]
    require(0 < row["thread_id"] == row["end_thread_id"] and row["pid"] == row["end_owner_pid"],
            "Owned window thread changed")
    require(start - .001 <= points[0]["start_ms"] and points[-1]["end_ms"] <= end + .001
            and abs(points[-1]["end_ms"] - end) < 100, "CPU samples outside Job interval")
    for i, point in enumerate(points):
        require(abs(point["start_ms"] - start - i*1000) < 200
                and 0 <= point["end_ms"]-point["start_ms"] < 100, "Missing CPU clock coverage")
    jobs = [idle["initial"], *(p["job"] for p in points), idle["final"]]
    if idle["stable_processes"]:
        require(all(j["TotalProcesses"] == jobs[0]["TotalProcesses"] and
                    j["ActiveProcesses"] == idle["before"]["member_count"] for j in jobs),
                "Process turnover in a supposedly stable Job")
    else:
        deltas(jobs, ("TotalProcesses",))
    total = deltas(jobs, ("TotalUserTime", "TotalKernelTime"))
    root, = [m for m in idle["before"]["members"] if m["pid"] == row["pid"]]
    require(root["image"].lower() == "qing-zip.exe", "Missing owned GUI")
    seconds = (points[-1]["start_ms"] - points[0]["start_ms"]) / 1000
    result = dict(job_core_percent=idle["core_percent"],
                  job_user_ms=total["TotalUserTime"]/10000,
                  job_kernel_ms=total["TotalKernelTime"]/10000,
                  private_bytes=idle["after"]["private_bytes"],
                  private_ws_bytes=idle["after"]["private_ws_bytes"],
                  ws_bytes=idle["after"]["ws_bytes"], job_peak_commit=row["peak_job_commit"])
    budget = {"user": total["TotalUserTime"], "kernel": total["TotalKernelTime"]}
    for target in ("root", "window_thread"):
        seq = [p[target] for p in points]
        created = seq[0]["created"]
        require(all(p["created"] == created for p in seq)
                and (created == root["created"] if target == "root" else created >= root["created"]),
                "CPU counter identity changed")
        delta = deltas(seq, ("user", "kernel", "cycles"))
        for k in ("user", "kernel"):
            # The two handles are queried in sequence. Allow a single
            # 15.625 ms accounting step near either boundary.
            require(delta[k] <= budget[k]+156250, "CPU counter exceeds parent budget")
            result[target+"_"+k+"_ms"] = delta[k]/10000
        result[target+"_core_percent"] = (delta["user"]+delta["kernel"])/1e5/seconds
        result[target+"_cycles"] = delta["cycles"]
        budget = delta
    return result


def review_row(folder, row, monitor):
    case, role, name = row["case"], row["build"], row["name"]
    require(row["archive_sha256"] == GUI[case] == row["archive_after"]
            and not row.get("forced_cleanup") and row["exit"] == 0
            and row["window"] == row["after_window"], "Fixture, window or process changed")
    window(row["window"], role, monitor)
    gui_values(row, monitor)
    validate_tree(row)
    before, after, idle = row["pre"], row["post"], row["idle"]
    require(row["matched_ms"] <= before["start_ms"] < before["end_ms"]
            <= idle["start_ms"] - SETTLE*1000 + 1 and idle["end_ms"] <= after["start_ms"]
            < after["end_ms"] <= row["final_capture_ms"] <= row["lifetime_ms"],
            "DWM probe overlaps settle or idle, or impossible clocks")
    modes = [flush_mode(p, row["desktop"]) for p in (before, after)]
    reference = template(case, role)
    captures = []
    for suffix, key in (("", "capture_sha256"), ("-after", "after_sha256")):
        require(re.fullmatch("[a-f0-9]{64}", row[key]), "Missing capture hash")
        image = validate_capture(folder / (name+suffix+".png"), row[key])
        captures.append(pixels(row, reference, image))
        if not suffix:
            home = role if case == "home" else None
            validate_observation(row, image, benchmark.signal_crop(reference, home), home)
    return dict(role=role, name=name, signals=timeline(row), modes=modes, captures=captures,
                stable=idle["stable_processes"],
                flush_ms=[distribution(p["waits_ms"][1:]) for p in (before, after)],
                gpu_max_engine_percent=idle["gpu"].get("max_engine_percent"))


def analyze(plan, report, folder, compiler, session):
    require(report["complete"] is True and "error" not in report
            and report["plan_sha256"] == digest(folder/"plan.json"), "Incomplete or unbound run")
    expected = list(schedule(plan["cases"], plan["rounds"]))
    rows = report["trials"]
    require(len(rows) == len(expected) == len({r["desktop"] for r in rows}), "Missing runs or repeated desktop")
    start, end = instant(report["started"]), instant(report["ended"])
    observed = session_span(session, start, end)
    flags = set()
    if not observed["covered"] or observed["max_gap_seconds"] > 2.5 or (
            observed["flags"] != [plan["host"]["session_flag"]]):
        flags.add("missing or mixed WTS observations")
    if not (instant(plan["prepared_utc"]) <= compiler[0] <= start < end <= compiler[1]):
        flags.add("incomplete compiler coverage")
    if any(a <= end and b >= start for a,b,_,_ in compiler[2]):
        flags.add("compiler observed")
    if plan["rounds"] == 1:
        flags.add("one diagnostic pair")
    previous = start
    cases = {}
    for row, step in zip(rows, expected, strict=True):
        require(all(row[k] == value for k, value in step.items()), "Wrong pairing or order")
        first, last = span(row)
        require(previous <= first < last <= end and row["tree_cleanup_ms"] <=
                (last-first).total_seconds()*1000 + 1, "Inconsistent process clocks")
        previous = last
        if row["compilers_at_start"] or row["compilers_after"] or row["idle"]["concurrent_compilers"]:
            flags.add("compiler at measurement boundary")
        item = review_row(folder, row, primary(plan["host"]["platform"]))
        if item["gpu_max_engine_percent"] is None:
            flags.add("GPU counters missing")
        else:
            item["signals"]["gpu_max_engine_percent"] = item["gpu_max_engine_percent"]
        cases.setdefault(step["case"], []).append(item)
    summary = {}
    for case, items in cases.items():
        modes = sorted(set(v for item in items for v in item["modes"]))
        comparable = len(modes) == 1 and modes[0] in ("250ms-like", "refresh-like")
        if not comparable:
            flags.add("DWM proxy inconsistent or unresolved for "+case)
        if not all(x["stable"] for x in items):
            flags.add("Job membership changed for "+case)
            comparable = False
        pairs = list(zip(items[::2], items[1::2], strict=True))
        keys = sorted(set.intersection(*(set(r["signals"]) for r in items)))
        fields = {k: measurements(pairs, lambda x: x["signals"][k])
                  for k in keys} if comparable else None
        summary[case] = dict(modes=modes, samples=items, paired=fields)
    return dict(strict_eligible=not flags, warnings=sorted(flags), session=observed, cases=summary)
