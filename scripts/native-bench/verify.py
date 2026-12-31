"""Audit raw benchmark receipts and their private-window captures without launching apps.

Validates coverage and internal consistency. A successful audit cannot establish
visual correctness, foreground presentation, physical input or a cold OS cache.
"""
from __future__ import annotations

import argparse
from collections import Counter
import json
from pathlib import Path
import re

from PIL import Image, ImageChops, ImageStat

import benchmark
from host import digest, require
from inventory import BASE
import legacy_ui
from metrics import distribution, validate_tree
from native_images import LEGACY_IMAGES
from stage_release import verify_release
import throughput


def read(path):
    data = json.loads(path.read_text(encoding="utf-8"))
    require(data.get("complete") is True and "error" not in data,
            f"Partial or failed run at {path}")
    require(data["trials"], "No trials were recorded")
    return data


def completed_prefix(path):
    """Retain only fully completed cases preceding an explicitly failed case.

    Never rewrite a failed receipt. The caller must surface this diagnostic
    separately from complete results, and strict verification always fails.
    """
    data = json.loads(path.read_text(encoding="utf-8"))
    require(data["complete"] is False and data.get("error"),
            "Expected an explicitly failed GUI receipt")
    failed = data["trials"][-1]
    require(failed.get("forced_cleanup") or failed.get("exit") != 0,
            "Expected a failed final GUI trial")
    cases = data["controls"]["cases"]
    kept = cases[:cases.index(failed["case"])]
    require(kept, "No complete earlier cases")
    prefix = [row for row in data["trials"] if row["case"] in kept]
    require(data["trials"][:len(prefix)] == prefix and
            all(r["case"] == failed["case"] for r in data["trials"][len(prefix):]),
            "Non-contiguous failure")
    print("FAILED GUI run", path, failed["name"], data["error"], "inspecting only", kept)
    return {**data, "trials": prefix, "controls": {**data["controls"], "cases": kept},
            "statistics": {k: v for k, v in data["statistics"].items() if k.split("/")[0] in kept}}


def validate_package(build, receipt, name):
    binaries = {k: v for k, v in receipt["files"].items()
                if k.startswith("runtime/") or ("/" not in k and k.endswith((".exe", ".dll")))}
    require(build["sha256"] == binaries[name] and build["package"] == binaries,
            "Benchmark baseline differs from the pinned portable release")


def validate_capture(path, checksum=None, size=None):
    if checksum:
        require(digest(path) == checksum, "Capture digest mismatch " + path.name)
    with Image.open(path) as im:
        require(im.format == "PNG" and im.mode == "RGB", "Expected an RGB PNG")
        if size:
            require(im.size == size, "Capture and Win32 window dimensions disagree")
        require(max(ImageStat.Stat(im).stddev) > 4, "Blank capture " + path.name)
        return im.copy()


def validate_observation(row, image, template, home=None):
    observed = row["observations"]
    elapsed, _, delta = observed[-1]
    require(row["hwnd_ms"] <= elapsed == row["matched_ms"] <= row["lifetime_ms"],
            "Matched time falls outside the window lifetime")
    require(0 <= delta <= .7 and all(sample[2] >= .7 for sample in observed[:-1]),
            "Row matching did not stop on the first threshold crossing")
    require(all(s[0] < t[0] for s, t in zip(observed, observed[1:])),
            "Capture timestamps are not increasing")
    require(row["previous_unmatched_ms"] == (observed[-2][0] if len(observed) > 1 else None),
            "Incorrect observation bracket")
    require(round(benchmark.visual_difference(image, template, home), 4) == delta,
            "Saved pixels do not match the observation")


def count_text(image, role, window):
    """Read the visible entry total independently of the row-label signal."""
    require(window["client"][2:] == [1650, 1200] and window["dpi"] == 144,
            "Recalibrate the item count box for this display")
    box = {"baseline": (336, 1115, 475, 1155),
           "candidate": (30, 1160, 138, 1195)}[role]
    region = image.crop(box).convert("L")
    require(ImageStat.Stat(region).stddev[0] > 8, "No item count text visible")
    # The older animated background can change brightness at launch while
    # the label itself is already intact. Isolate dark glyphs on the two
    # reviewed light surfaces, independently of the row timing threshold.
    return region.point(lambda value: 255 if value <= 190 else 0)


def count_matches(current, reference):
    overlap = ImageChops.darker(current, reference).histogram()[255]
    union = ImageChops.lighter(current, reference).histogram()[255]
    return union > 0 and overlap / union >= .99


def validate_run(path, data, *, counts=False):
    rows, controls = data["trials"], data["controls"]
    builds = list(data["builds"])
    cases = controls.get("cases", list(dict.fromkeys(row["case"] for row in rows)))
    require(data["reference_commit"] == BASE, "Unexpected source revision")
    require(set(builds) <= {"baseline", "candidate"} and set(cases) <= set(benchmark.SIZES),
            "Unexpected package role or test case")
    expected = []
    for case in cases:
        for turn in range(1 + controls["rounds"] * 2):
            phase = "calibration" if turn == 0 else ("fresh" if turn % 2 else "warm")
            rep = (turn + 1) // 2
            order = builds[::-1] if (rep + (phase == "warm")) % 2 else builds
            for role in order:
                expected.append((case, role, rep, phase))
    require([(r["case"], r["build"], r["rep"], r["phase"]) for r in rows] == expected,
            "Missing, duplicated or misordered GUI trials")
    require(data["statistics"] == benchmark.summary(rows), "GUI summaries disagree with raw data")
    warnings = Counter()
    templates, viewport, fixture_hashes, totals = {}, {}, {}, {}
    spacing = []
    for row in rows:
        case, role, phase = row["case"], row["build"], row["phase"]
        name = f"{case}-{row['rep']:02d}-{phase}-{role}"
        require(row["name"] == name and row["exit"] == 0 and not row.get("forced_cleanup")
                and not row["webview_instrumented"], "Abnormal process or CDP-enabled startup run")
        require(row["peak_job_commit"] > 0, "Missing job peak")
        if "children_after_grace" in row:
            require(not row["children_after_grace"], "Child survived the root grace period")
        elif row["accounting"]["ActiveProcesses"]:
            warnings["root-only exit observed before job cleanup"] += 1
        if row["compilers_at_start"] or row.get("idle", {}).get("concurrent_compilers"):
            warnings["compiler present (including calibrations)"] += 1
        sha = row["archive_sha256"]
        require(sha == fixture_hashes.setdefault(case, sha) and
                ((case == "home" and sha is None) or (case != "home" and re.fullmatch("[0-9a-f]{64}", sha))),
                "Different inputs within a GUI case")
        capture = path.parent / (name + ".png")
        if case == "quick":
            require(row["verified_files"] == benchmark.SIZES["quick"] and
                    0 < row["all_paths_observed_ms"] <= row["outputs_verified_ms"] <= row["lifetime_ms"],
                    "Invalid quick-extract output receipt")
            if "pending_name_samples" in row:
                require(row["verified_after_exit"], "Outputs were not verified after exit")
            if "window" in row:
                validate_capture(capture, row.get("capture_sha256"))
            continue
        validate_tree(row)
        if not row["idle"]["stable_processes"]:
            warnings["unstable idle tree"] += 1
        if "unavailable" in row["idle"]["gpu"]:
            warnings["no GPU sample"] += 1
        window = row["window"]
        geom = (window["monitor"], window["hz"], window["dpi"], window["client"])
        if viewport.setdefault(case, geom) != geom:
            warnings["different display, scale, refresh or client size"] += 1
        if controls.get("client_pixels"):
            require(window["client"][2:] == controls["client_pixels"], "Client size normalization failed")
        x, y, right, bottom = window["rect"]
        image = validate_capture(capture, row.get("capture_sha256"), (right-x, bottom-y))
        if counts and case in ("archive", "large"):
            current = count_text(image, role, window)
            expected_count = totals.setdefault((case, role), current)
            require(count_matches(current, expected_count), "Unexpected item count region " + name)
        home = role if case == "home" and controls.get("home_actions") else None
        if case == "home" and not home:
            continue
        if home:
            require(window["client"][2:] == [1650, 1200] and window["dpi"] == 144,
                    "Check home crop calibration for this geometry")
        if phase == "calibration":
            template = benchmark.signal_crop(image, home)
            require(ImageStat.Stat(template).stddev[0] > 8, "Empty row reference")
            templates[case, role] = template
        else:
            validate_observation(row, image, templates[case, role], home)
            if row["previous_unmatched_ms"]:
                spacing.append(row["matched_ms"] - row["previous_unmatched_ms"])
    print("GUI", len(rows), "runs, observation gap (ms)", distribution(spacing))
    return warnings


def validate_ui(path, data):
    rows = data["trials"]
    require(data["statistics"] == legacy_ui.summary(rows), "UI summaries disagree with raw data")
    require([(r["case"], r["rep"]) for r in rows] ==
            [(case, rep) for case in ("archive", "large") for rep in range(1, data["rounds"] + 1)],
            "Missing or duplicate interaction sequences")
    count = 0
    for row in rows:
        require(row["exit"] == 0 and not row.get("forced_cleanup") and row["webview_instrumented"],
                "Abnormal UI diagnostic exit")
        require(len(row["observed_ms"]) == 14 and min(row["observed_ms"].values()) > 0,
                "Missing input events")
        require(len(row["captures"]) == (9 if row["rep"] == 1 else 0), "Missing UI screenshots")
        for name, sha in row["captures"].items():
            require(re.fullmatch(r"(archive|large)-[a-z0-9_]+\.png", name), "Invalid capture name")
            validate_capture(path.parent / name, sha)
            count += 1
        scroll = row["scroll"]
        frames = scroll["intervals_ms"]
        require(len(frames) == 200 and min(frames) > 0 and scroll["visible"] and
                scroll["end"] > scroll["start"] + 1000 and
                distribution(frames) == scroll["statistics"] and
                scroll["over_two_display_periods"] == sum(t > 2000/row["window"]["hz"] for t in frames)
                and scroll["over_50ms"] == sum(t > 50 for t in frames), "Invalid rAF sequence")
    print("UI", len(rows), "runs,", count, "captures")
    return Counter({"compiler present": sum(bool(r["compilers_at_start"]) for r in rows)})


def validate_cli(data):
    rows = data["trials"]
    require(data["statistics"] == throughput.summary(rows), "CLI summaries disagree with raw data")
    roles = list(data["builds"])
    require(set(roles) <= {"baseline", "candidate"}, "Unexpected CLI package")
    require([(r["case"], r["rep"], r["build"]) for r in rows] == [
        (case, rep, role) for case in ("small.zip", "small.7z", "mixed.zip", "mixed.7z")
        for rep in range(1, data["rounds"] + 1) for role in (roles[::-1] if rep % 2 else roles)],
        "Missing, duplicated or misordered CLI trials")
    warnings = Counter()
    for row in rows:
        corpus = data["corpora"][row["case"]]
        require(row["verified_files"] == corpus["files"] and
                row["archive_sha256"] == corpus["archive_sha256"], "CLI fixture differs")
        for kind in ("create", "test", "extract"):
            run = row[kind]
            require(run["exit_code"] == 0 and run["samples"] and run["job_total_processes"] > 0
                    and run["job_peak_private_commit_bytes"] > 0, "Missing CLI samples")
            require(run["mib_per_second"] == corpus["bytes"] / (1024**2 * run["elapsed_ms"] / 1000),
                    "Invalid throughput")
            if run["compilers"]:
                warnings["compiler present during CLI process"] += 1
    print("CLI", len(rows) * 3, "operations")
    return warnings


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", type=Path, required=True, help="Staged baseline directory")
    parser.add_argument("--gui", type=Path, nargs="+", help="One or more run.json")
    parser.add_argument("--failed-gui", type=Path, help="Diagnose complete cases in a failed run")
    parser.add_argument("--ui", type=Path, help="Legacy ui.json")
    parser.add_argument("--paired", type=Path, help="Paired UI paired.json")
    parser.add_argument("--cli", type=Path, help="CLI cli.json")
    parser.add_argument("--build-json", type=Path,
                        help="Cross-check all GUI, paired UI and CLI runs against one build.json")
    parser.add_argument("--strict", action="store_true", help="Fail on sampling caveats")
    parser.add_argument("--counts", action="store_true",
                        help="Check archive totals against the two reviewed calibration labels")
    args = parser.parse_args()
    if not any((args.gui, args.failed_gui, args.ui, args.paired, args.cli)):
        parser.error("Supply at least one benchmark receipt")
    if args.build_json and (args.ui or args.failed_gui or
                            not (args.gui and args.paired and args.cli)):
        parser.error("Cross-check requires --gui, --paired and --cli, without legacy or failed data")
    receipt = verify_release(args.release)
    warnings = []
    gui_runs = []
    for path in args.gui or []:
        data = read(path)
        gui_runs.append(data)
        if "baseline" in data["builds"]:
            validate_package(data["builds"]["baseline"], receipt, "qing-zip.exe")
        warnings.append((path, validate_run(path, data, counts=args.counts)))
    if args.failed_gui:
        data = completed_prefix(args.failed_gui)
        if "baseline" in data["builds"]:
            validate_package(data["builds"]["baseline"], receipt, "qing-zip.exe")
        caveats = validate_run(args.failed_gui, data, counts=args.counts)
        caveats["partial data from FAILED run"] += 1
        warnings.append((args.failed_gui, caveats))
    if args.ui:
        data = read(args.ui)
        validate_package(data["build"], receipt, "qing-zip.exe")
        warnings.append((args.ui, validate_ui(args.ui, data)))
    if args.paired:
        import audit_pair
        paired = read(args.paired)
        validate_package(paired["builds"]["baseline"], receipt, "qing-zip.exe")
        warnings.append((args.paired, audit_pair.validate(args.paired, paired, validate_capture)))
    if args.cli:
        cli = read(args.cli)
        validate_package(cli["builds"]["baseline"], receipt, LEGACY_IMAGES.cli)
        warnings.append((args.cli, validate_cli(cli)))
    if args.build_json:
        audit_pair.cohort(args.build_json, gui_runs, paired, cli)
        print("Matching packages, run controls, fixtures and platform verified.")
    for path, findings in warnings:
        print(path, dict(+findings))
    if args.strict and any(+findings for _, findings in warnings):
        raise RuntimeError("Sampling caveats present")
    print("Receipt consistency checked. Inspect screenshots and scope before making comparisons.")


if __name__ == "__main__":
    main()
