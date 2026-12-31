"""Attribute native startup time, separate from the uninstrumented paired trials.

This diagnostic process traces its own startup and writes only after close.
The first GPUI callback is not a display timestamp. The HWND observation
precedes UI Automation. Both are distinct from the first visible list.
"""
import argparse
import json
from pathlib import Path
import time

from benchmark import binding, fixture, MARKER
from host import digest, ms, private_app, require, temporary_data
from metrics import competing_compilers, distribution, platform_info
from native_access import Access

PHASES = ("instance_ready", "startup_dispatched", "gpui_platform", "gpui_run",
          "settings_joined", "opening_window", "building_view", "appearance_ready",
          "accessibility_ready", "view_built", "window_returned", "present_scheduled")


def measure(exe, profile, sample):
    args = [] if sample is None else [sample]
    row = {}
    workers = set(competing_compilers())
    with private_app(exe, args, profile, row,
                     extra_env={"QING_ZIP_LAUNCH_TIMES": "1"}) as app:
        hwnd = app.hwnd()
        row["hwnd_observed_ms"] = ms(app.start)
        if sample is not None:
            Access(app, hwnd).find(MARKER, Access.ENTRY)
        else:
            Access(app, hwnd).find("工具箱", Access.BUTTON)
        row["uia_observed_ms"] = ms(app.start)
        time.sleep(.12)
    row["observed_compilers"] = sorted(workers.union(competing_compilers()))
    record = profile / "temp" / f"launch-{row['pid']}.json"
    trace = json.loads(record.read_text(encoding="utf8"))
    resume = row.pop("resume_unix_us")
    marks = dict(trace["marks_us"])
    previous = 0
    spans = {}
    for end in PHASES:
        require(marks.get(end, -1) >= previous, f"Missing or inverted stage {end}")
        spans[end] = (marks[end] - previous) / 1000
        previous = marks[end]
    row["stage_ms"] = spans
    row["marks_us"] = marks
    row["resume_to_main_ms"] = (trace["entry_unix_us"] - resume)/1000
    require(row["resume_to_main_ms"] >= 0, "Check system clock synchronization")
    if sample is not None:
        require("listing_received" in marks, "No archive listing in timeline")
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=8)
    parser.add_argument("--cases", nargs="+", choices=("home","archive","large"),
                        default=["home", "archive"])
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    require(exe.name == "qing-zip.exe" and args.rounds > 0, "Expected a native executable and rounds")
    package = binding(exe)
    args.out.mkdir(parents=True, exist_ok=False)
    rows = []
    report = dict(package=package, platform=platform_info(), inputs={}, trials=rows, summary={},
                  units="milliseconds unless suffixed _us", purpose="instrumented startup attribution")
    receipt = args.out/"timeline.json"
    for case in args.cases:
        with temporary_data() as root:
            sample = fixture(root, case)
            initial = None if not sample else digest(sample)
            report["inputs"][case] = initial
            for i in range(args.rounds):
                for state in ("fresh", "reused"):
                    row = measure(exe, root/f"profile-{i}", sample)
                    row.update(case=case, state=state, round=i)
                    rows.append(row)
                    receipt.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf8")
            if sample:
                require(digest(sample) == initial, "Archive changed")
        for state in ("fresh", "reused"):
            subset = [x for x in rows if x["case"] == case and x["state"] == state]
            total = report["summary"][f"{case}-{state}"] = {}
            for key in ("create_suspended_ms","before_resume_ms","resume_to_main_ms",
                        "hwnd_observed_ms","uia_observed_ms"):
                total[key] = distribution([r[key] for r in subset])
            for end in PHASES:
                total[end] = distribution([r["stage_ms"][end] for r in subset])
            for name in ("settings_ready","requests_ready","first_frame_callback","listing_received"):
                total[f"at_{name}"] = distribution([r["marks_us"][name]/1000 for r in subset
                                                    if name in r["marks_us"]])
            top = sorted(PHASES, key=lambda k: total[k]["median"], reverse=True)[:3]
            print(case, state, "ms", {k: total[k]["median"] for k in top}, flush=True)
    require(binding(exe) == package, "Build changed during measurement")
    receipt.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf8")


if __name__ == "__main__":
    main()
