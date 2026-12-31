"""Attribute native home Job commit peaks, without including diagnostics in A/B timing."""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
import json
from pathlib import Path
import threading
import time

import win32job

from host import digest, ms, private_app, require, temporary_data
from inputs import WindowInput
from metrics import competing_compilers, distribution, job_memory, platform_info
from paired_ui import build_binding


MODES = ("default", "capture", "resize", "both", "delayed")
RESIZE = ("resize", "both", "delayed")
CAPTURE = ("capture", "both", "delayed")
STAGES = ("resumed", "hwnd", "before_size", "after_size", "after_print", "settled", "idle")
CLIENT = (1650, 1200)


def reading(app):
    info = win32job.QueryInformationJobObject(app.job, win32job.JobObjectExtendedLimitInformation)
    return dict(ms=ms(app.start), peak=info["PeakJobMemoryUsed"])


def opening(app, row, record_history):
    if not record_history:
        return app.hwnd()
    done = threading.Event()

    def observe():
        history = []
        while not done.is_set():
            point = reading(app)
            if not history or history[-1]["peak"] != point["peak"]:
                history.append(point)
            done.wait(.01)
        return history

    with ThreadPoolExecutor(max_workers=1) as pool:
        monitor = pool.submit(observe)
        try:
            return app.hwnd()
        finally:
            done.set()
            row["opening_peaks"] = monitor.result()


def trial(exe, profile, row, record_history):
    mode = row["mode"]
    marks = row["marks"] = {}
    row["compilers_at_start"] = competing_compilers()
    row["started_utc"] = datetime.now(timezone.utc).isoformat()
    with private_app(exe, [], profile, row) as app:
        def mark(stage):
            marks[stage] = reading(app)

        mark("resumed")
        hwnd = opening(app, row, record_history)
        observed = time.perf_counter()
        mark("hwnd")
        row["initial"] = app.info(hwnd)
        if mode == "delayed":
            time.sleep(.5)
        mark("before_size")
        if mode in RESIZE:
            WindowInput(app, hwnd).resize(*CLIENT)
        mark("after_size")
        row["window"] = app.info(hwnd)
        if mode in CAPTURE:
            # Do not retain pixel content or add PNG encoding cost.
            app.capture(hwnd).close()
        mark("after_print")
        time.sleep(.25)
        mark("settled")
        time.sleep(max(0, observed + 1.75 - time.perf_counter()))
        row["memory"] = job_memory(app)
        mark("idle")
    row["ended_utc"] = datetime.now(timezone.utc).isoformat()
    row["compilers_at_exit"] = competing_compilers()
    check_row(row)


def check_row(row):
    require(row["exit"] == 0 and not row["children_after_grace"] and not row.get("forced_cleanup")
            and not row["webview_instrumented"] and row["accounting"]["TotalProcesses"] == 1,
            "Expected one normally closed native home process")
    initial, window = row["initial"], row["window"]
    require(tuple(window["client"][2:]) == (CLIENT if row["mode"] in RESIZE else
            tuple(initial["client"][2:])), "Wrong client geometry")
    mem = row["memory"]
    require(mem["member_count"] == 1 and mem["members"][0]["pid"] == row["pid"],
            "Unexpected Job membership")
    marks = row["marks"]
    require(tuple(marks) == STAGES, "Missing memory stage")
    times = [marks[s]["ms"] for s in STAGES] + [row["lifetime_ms"]]
    peaks = [marks[s]["peak"] for s in STAGES] + [row["peak_job_commit"]]
    if "opening_peaks" in row:
        require(row["opening_peaks"], "No startup peak samples")
        times[1:1] = [s["ms"] for s in row["opening_peaks"]]
        peaks[1:1] = [s["peak"] for s in row["opening_peaks"]]
    require(times == sorted(times) and peaks == sorted(peaks) and peaks[-1] > 0,
            "Non-monotonic commit peak or clock")


def plan(builds, rounds):
    for rep in range(1, rounds + 1):
        offset = (rep - 1) % len(MODES)
        for mode in MODES[offset:] + MODES[:offset]:
            for version in builds[::-1] if (rep + MODES.index(mode)) % 2 else builds:
                yield rep, mode, version


def summarize(report):
    rows = report["trials"]
    actual = [(r["round"], r["mode"], r["version"]) for r in rows]
    require(actual == list(plan(list(report["builds"]), report["rounds"])),
            "Incomplete or out-of-order diagnostic run")
    native = rows[0]["initial"]
    fields = ("client", "dpi", "hz", "monitor")
    for row in rows:
        check_row(row)
        require(all(row["initial"][key] == native[key] for key in fields),
                "Initial window conditions changed")
    result = {}
    for version in report["builds"]:
        for mode in MODES:
            selected = [r for r in rows if r["version"] == version and r["mode"] == mode]
            groups = {stage: distribution(r["marks"][stage]["peak"] for r in selected)
                      for stage in STAGES}
            groups["exited"] = distribution(r["peak_job_commit"] for r in selected)
            groups["idle_private"] = distribution(r["memory"]["private_bytes"] for r in selected)
            result[f"{version}/{mode}"] = groups
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, action="append", required=True,
                        help="Repeat for each native Release. Expects a matching build.json.")
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--opening-history", action="store_true",
                        help="Poll the private Job peak about every 10 ms until first HWND")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    require(args.rounds > 0, "Expected positive rounds")
    builds = {}
    for path in args.exe:
        require(path.name == "qing-zip.exe", "Expected packaged qing-zip.exe")
        release = build_binding(path, False)
        key = release["sha256"][:12]
        require(key not in builds, "Repeated executable identity")
        builds[key] = release
    args.out.mkdir(parents=True, exist_ok=False)
    receipt = args.out / "peaks.json"
    data = dict(complete=False, rounds=args.rounds, builds=builds, trials=[],
                platform=platform_info(), script_sha256=digest(Path(__file__)),
                opening_history=args.opening_history,
                scope="Private desktop home. PeakJobMemoryUsed in bytes. Fresh profile per run. "
                      "Stage times are diagnostics, never substitute for startup or frame latency.")

    def save():
        receipt.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")

    try:
        with temporary_data() as root:
            for rep, mode, version in plan(list(builds), args.rounds):
                row = dict(version=version, mode=mode, round=rep)
                data["trials"].append(row)
                trial(Path(builds[version]["path"]), root / f"{version}-{mode}-{rep}", row,
                      args.opening_history)
                print(version, mode, rep, round(row["peak_job_commit"] / 2**20, 2), flush=True)
                save()
        for package in builds.values():
            require(build_binding(Path(package["path"]), False) == package, "Package changed")
        data["statistics"] = summarize(data)
        data["complete"] = True
    except Exception as error:
        data["error"] = repr(error)
        raise
    finally:
        save()


if __name__ == "__main__":
    main()
