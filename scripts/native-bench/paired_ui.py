"""Measure matched Windows input-to-PrintWindow transitions for both archives.

The baseline's DOM and native UIA are used only in untimed calibration.
Independently review each build's captures before interpreting the results.
"""
from __future__ import annotations

import argparse
from contextlib import ExitStack, nullcontext
from datetime import datetime, timezone
import json
from pathlib import Path
import time

from benchmark import (MARKER, REFERENCE, SIZES, binding, fixture, measurement_sources,
                       signal_crop, wait_content)
from host import digest, display_modes, ms, private_app, require, temporary_data
import dark_surfaces
from inputs import WindowInput
from metrics import competing_compilers, distribution, platform_info, process_interval
from native_access import Access
from native_images import native_helpers
from scenes import PREPARATION, STEPS, action, settled_step
from transition import Transition, distance, gray, matched


def build_binding(path, diagnostic):
    build = binding(path)
    if diagnostic:
        return build
    receipt = path.resolve().parent.parent / "build.json"
    data = json.loads(receipt.read_text(encoding="utf-8"))
    runtime = {name: sha for name, sha in data["files"].items()
               if name.startswith("runtime/") or
               ("/" not in name and name.lower().endswith((".exe", ".dll")))}
    require(data["target"] == "x86_64-pc-windows-msvc" and
            data["files"]["qing-zip.exe"] == build["sha256"] and
            runtime == build["package"],
            "Candidate differs from the packaged x64 Release")
    build["build_json_sha256"] = digest(receipt)
    native_helpers(build["build_json_sha256"]).check(runtime)
    return build


def capture(out, row, name, image, pending=None):
    if pending is not None:
        pending.append((name, image))
        return
    path = out / f"{row['case']}-{row['build']}-{row['rep']:02d}-{name}.png"
    image.save(path)
    row["captures"][name] = dict(path=path.name, sha256=digest(path))


def dispatch(control, event):
    operation, *args = event
    return {"click": control.click, "text": control.text, "key": control.key,
            "resize": control.resize}[operation](*args)


def calibrate(app, hwnd, row, out, source, client):
    baseline = row["build"] == "baseline"
    plan = {}
    with (app.legacy_page() if baseline else nullcontext()) as page:
        if page:
            page.listing(MARKER, SIZES[row["case"]])
            row["webview_version"] = page.js("navigator.userAgent")
        ui = None if page else Access(app, hwnd)
        control = WindowInput(app, hwnd, webview=baseline)
        for name in ("initial", *STEPS):
            step = row["steps"][name] = {}
            if name != "initial":
                step["event"] = action(name, source, client, page=page, ui=ui)
                dispatch(control, step["event"])
            image = settled_step(app, hwnd, control, name, row["case"], step, page=page, ui=ui)
            capture(out, row, name, image)
            if name == "initial" or name in PREPARATION:
                plan[name] = (step.get("event"), image)
            else:
                change = Transition(before, image, step.get("result_box"))
                step["reference"] = change.reference
                plan[name] = (step["event"], change)
            before = image
    return plan


def sample(app, hwnd, start, change, step, name, row, out, pending=None, surfaces=None):
    readings = step["readings"] = []
    while time.perf_counter() < start + 10:
        tick = time.perf_counter()
        image = app.capture(hwnd)
        stop = time.perf_counter()
        stamp = round((stop-start)*1000, 3)
        capture_ms = round((stop-tick)*1000, 3)
        score = change.compare(image)
        readings.append([stamp, capture_ms, score])
        alternate = dark_surfaces.exact_match(surfaces, score, image) if name == "dark" else None
        if matched(score) or alternate:
            if alternate:
                step["exact_dark"] = alternate
            step.update(observed_ms=stamp, previous_unmatched_ms=(
                readings[-2][0] if len(readings) > 1 else None))
            if row["rep"] == 1 or alternate:
                capture(out, row, name, image, pending)
            return
        time.sleep(.006)
    capture(out, row, "timeout-" + name, image)
    raise TimeoutError(f"Unmatched transition {name}, final score {readings[-1]}")


def replay(app, hwnd, plan, row, out, first_sort=False, interaction_load=False, surfaces=None):
    initial = plan["initial"][1]
    previous = wait_content(app, hwnd, signal_crop(initial), row)
    if not first_sort:
        time.sleep(.25)
        previous = app.capture(hwnd)
    require(previous.size == initial.size and distance(gray(previous), gray(initial)) <= 1.5,
            "Initial replay differs from the calibration layout")
    if row["rep"] == 1 and not first_sort:
        capture(out, row, "initial", previous)
    control = WindowInput(app, hwnd, webview=row["build"] == "baseline")
    # Initialize PDH only after the first sort. Keep full PNG encoding outside
    # the measured interaction interval, including on the first observed run.
    pending = [] if interaction_load else None
    with ExitStack() as stack:
        for name in STEPS:
            if interaction_load and name == "extract_menu":
                row["interaction_load"] = stack.enter_context(process_interval(app))
            event, template = plan[name]
            step = row["steps"][name] = dict(event=event)
            start = dispatch(control, event)
            if interaction_load:
                step["sent_ms"] = (start-app.start)*1000
            if name in PREPARATION:
                time.sleep(.25)
                current = app.capture(hwnd)
                require(current.size == template.size and distance(gray(current), gray(template)) <= 1.5,
                        "Preparation failed at " + name)
                if row["rep"] == 1:
                    capture(out, row, name, current, pending)
            else:
                sample(app, hwnd, start, template, step, name, row, out, pending, surfaces)
                if first_sort and name == "sort_desc":
                    sent = round((start - app.start) * 1000, 3)
                    row.update(first_input_ms=sent,
                               sorted_ms=round(sent + step["observed_ms"], 3))
                    # Do not encode a full PNG on the hot path before first input.
                    if row["rep"] == 1:
                        capture(out, row, "initial", previous, pending)
                time.sleep(.25)
    for name, image in pending or ():
        capture(out, row, name, image)


def summary(rows):
    groups = {}
    for row in rows:
        if row["rep"] and row.get("exit") == 0:
            key = row["case"] + "/" + row["build"]
            group = groups.setdefault(key, {})
            if sample := row.get("interaction_load"):
                for field in ("seconds", "cpu_seconds", "core_percent"):
                    group.setdefault("interaction_" + field, []).append(sample[field])
                for phase in ("before", "after"):
                    for field in ("member_count", "private_bytes", "private_ws_bytes", "ws_bytes"):
                        group.setdefault(f"interaction_{phase}_{field}", []).append(sample[phase][field])
                gpu = sample["gpu"]
                if sample["stable_processes"] and "max_engine_percent" in gpu:
                    group.setdefault("interaction_gpu_busiest_engine_percent", []).append(
                        gpu["max_engine_percent"])
            if "sorted_ms" in row:
                for field in ("hwnd_ms", "matched_ms", "first_input_ms", "sorted_ms"):
                    group.setdefault(field, []).append(row[field])
            for name in STEPS:
                if name not in PREPARATION:
                    group.setdefault(name, []).append(row["steps"][name]["observed_ms"])
    return {key: {name: distribution(raw) for name, raw in values.items()}
            for key, values in groups.items()}


def run_case(root, out, case, args, data):
    source = fixture(root, case)
    expected = digest(source)
    plans, surfaces, display = {}, {}, None
    builds = ("baseline", "candidate")
    for rep in range(args.rounds + 1):
        for role in (builds[::-1] if rep % 2 else builds):
            row = dict(case=case, build=role, archive_sha256=expected, rep=rep,
                       compilers_at_start=competing_compilers(), captures={}, steps={})
            data["trials"].append(row)
            profile = root / f"{case}-{role}-{rep}"
            row["started_utc"] = datetime.now(timezone.utc).isoformat()
            with private_app(getattr(args, role), [source], profile, row,
                             webview=rep == 0 and role == "baseline") as app:
                hwnd = app.hwnd()
                row["hwnd_ms"] = ms(app.start)
                WindowInput(app, hwnd).resize(*args.client)
                info = row["window"] = app.info(hwnd)
                current = [info[k] for k in ("dpi", "hz", "monitor", "client")]
                if display is None:
                    display = current
                require(current == display and list(info["client"][2:]) == args.client,
                        "Both builds require the same monitor, DPI, refresh rate and client size")
                if rep == 0:
                    plans[role] = calibrate(app, hwnd, row, out, source, args.client)
                    surfaces[role] = dark_surfaces.references(out, data, row)
                else:
                    replay(app, hwnd, plans[role], row, out, args.first_sort,
                           args.interaction_load, surfaces[role])
            row["ended_utc"] = datetime.now(timezone.utc).isoformat()
            require(digest(source) == expected, "Archive was modified")
            print(case, rep, role, "complete", flush=True)
            save(out, data)


def save(out, data):
    if data["complete"] and not data["diagnostic"]:
        data["statistics"] = summary(data["trials"])
    (out / "paired.json").write_text(json.dumps(data, indent=2, ensure_ascii=False),
                                     encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=10)
    parser.add_argument("--interaction-load", action="store_true",
                        help="Measure job CPU, GPU and memory after sorting until the final theme settles")
    parser.add_argument("--first-sort", action="store_true",
                        help="Attempt the first name sort at the first matching list image")
    parser.add_argument("--diagnostic", action="store_true",
                        help="Allow a private development copy. No release statistics.")
    parser.add_argument("--client", nargs=2, type=int, default=[1650, 1200])
    parser.add_argument("--cases", nargs="+", choices=["archive", "large"],
                        default=["archive", "large"])
    parser.add_argument("--dark-reference", action="append", nargs=4, default=[],
                        metavar=("ROLE", "CASE", "RUN", "SHA256"),
                        help="Allow exact RGB identity to this earlier untimed dark calibration")
    args = parser.parse_args()
    if (args.rounds < 1 or len(args.cases) != len(set(args.cases)) or
            min(args.client) < 640 or max(args.client) > 8192):
        parser.error("Expected positive rounds, unique cases and 640..8192 client dimensions")
    out = args.out.resolve()
    builds = dict(baseline=binding(args.baseline),
                  candidate=build_binding(args.candidate, args.diagnostic))
    require(builds["baseline"]["sha256"] != builds["candidate"]["sha256"], "Identical executables")
    out.mkdir(parents=True, exist_ok=False)
    data = dict(started=datetime.now(timezone.utc).isoformat(), platform=platform_info(),
                reference_commit=REFERENCE, builds=builds, complete=False, trials=[],
                diagnostic=args.diagnostic, rounds=args.rounds, cases=args.cases,
                first_sort=args.first_sort, interaction_load=args.interaction_load,
                monitors=display_modes(), client=args.client,
                scope="Unswitched Windows desktop. Private WM_* to the first sampled matching "
                      "PrintWindow. No presentation, hardware latency or frame-rate measurement. "
                      "Rep 0 only: CDP/UIA semantic calibration. Review captures independently.",
                scripts=measurement_sources())
    if args.dark_reference:
        data["dark_references"] = dark_surfaces.declarations(args.dark_reference, args.cases)
        data["scope"] += " Exact additional dark references declared before opening windows."
        save(out, data)
    if args.interaction_load:
        data["scope"] += (
            " Post-sort job interval covers extract_menu through dark including preparation, "
            "PrintWindow polling and 250 ms waits. PNG encoding deferred. GPU is the busiest "
            "engine among matched member counters, sampled separately from CPU accounting.")
    try:
        with temporary_data() as root:
            for case in args.cases:
                run_case(root, out, case, args, data)
        require(builds["baseline"] == binding(args.baseline) and
                builds["candidate"] == build_binding(args.candidate, args.diagnostic),
                "Package changed during evaluation")
        data["complete"] = True
    except Exception as error:
        data["error"] = repr(error)
        raise
    finally:
        save(out, data)


if __name__ == "__main__":
    main()
