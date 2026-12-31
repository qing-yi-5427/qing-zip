"""Recompute paired calibration masks and replay endpoints from saved evidence."""
from __future__ import annotations

from collections import Counter
import json
import re

from benchmark import PARENT_SCRIPTS, signal_crop, visual_difference
import dark_surfaces
from host import digest, require
from inventory import BASE
from metrics import distribution, validate_tree
from native_images import GUI, LEGACY_IMAGES, native_helpers
from paired_ui import summary
from scenes import PREPARATION, STEPS, first
from transition import Transition, distance, gray, matched


def measurement_cohort(runs):
    scripts = [run.get("scripts", {}) for run in runs]
    # Previous cohorts omitted the shared desktop driver from all receipts.
    if not any("compare-slim-desktop.py" in files for files in scripts):
        return
    active = (*PARENT_SCRIPTS, "benchmark.py", "paired_ui.py", "throughput.py", "host.py",
              "metrics.py", "inputs.py", "native_access.py", "scenes.py", "transition.py")
    if any("native_images.py" in files for files in scripts):
        active += ("native_images.py",)
    if any("dark_surfaces.py" in files for files in scripts):
        active += ("dark_surfaces.py",)
    for name in active:
        check = scripts[0].get(name, "")
        require(re.fullmatch(r"[a-f0-9]{64}", check) and
                all(files.get(name) == check for files in scripts),
                "Different or missing measurement source: " + name)


def cohort(manifest, gui_runs, ui, cli):
    """Reject a report combining different candidates, workloads or machines."""
    require(gui_runs and ui and cli and not ui["diagnostic"],
            "Need complete Release GUI, paired UI and CLI receipts")
    require(ui["builds"]["candidate"]["build_json_sha256"] == digest(manifest),
            "Wrong packaging receipt")
    candidate = native_helpers(ui["builds"]["candidate"]["build_json_sha256"])
    package = json.loads(manifest.read_text(encoding="utf-8"))
    files = {name: sha for name, sha in package["files"].items()
             if name.startswith("runtime/") or
             ("/" not in name and name.lower().endswith((".exe", ".dll")))}
    require(package["target"] == "x86_64-pc-windows-msvc" and
            ui["builds"]["candidate"]["package"] == files, "Different native runtime")
    candidate.check(files)
    LEGACY_IMAGES.check(ui["builds"]["baseline"]["package"])
    require(sorted(ui["cases"]) == ["archive", "large"] and
            sorted(k for g in gui_runs for k in g["controls"]["cases"]) ==
            ["archive", "home", "large", "quick"], "Missing or duplicate GUI cases")
    configs = [{k: v for k, v in g["controls"].items() if k != "cases"} for g in gui_runs]
    require(all(c == configs[0] for c in configs) and
            configs[0]["client_pixels"] == ui["client"] and
            configs[0]["rounds"] == ui["rounds"] == cli["rounds"],
            "Different paired controls")
    measurement_cohort((ui, *gui_runs, cli))
    fixtures = {}
    for run in (ui, *gui_runs, cli):
        require(run["platform"] == ui["platform"] and
                set(run["builds"]) == {"candidate", "baseline"}, "Different paired environment")
        for role, image in run["builds"].items():
            layout = LEGACY_IMAGES if role == "baseline" else candidate
            name = layout.cli if run is cli else GUI
            require(image["package"] == ui["builds"][role]["package"] and
                    image["sha256"] == image["package"][name], "Different paired executable")
        if run is cli:
            continue
        for row in run["trials"]:
            key, sha = row["case"], row["archive_sha256"]
            require(fixtures.setdefault(key, sha) == sha, "Paired archives differ across runs")


def readings(step, *, verified_alternate=False):
    samples = step["readings"]
    require(samples and all(0 < cost <= stamp for stamp, cost, _ in samples) and
            all(a[0] < b[0] for a, b in zip(samples, samples[1:])), "Invalid pixel timing")
    normal = matched(samples[-1][2])
    require(verified_alternate == ("exact_dark" in step) and
            (not normal if verified_alternate else normal) and
            all(not matched(s[2]) for s in samples[:-1]),
            "Replay did not stop on first pixel match")
    before = samples[-2][0] if len(samples) > 1 else None
    require(samples[-1][0] == step["observed_ms"] and step["previous_unmatched_ms"] == before,
            "Reported transition disagrees with observed time bracket")
    return samples[-1][0] - (before or 0)


def first_response(row):
    """Check start -> first list -> sort click -> first sorted image in the same process."""
    observed = row["observations"]
    require(0 < row["hwnd_ms"] <= observed[-1][0] == row["matched_ms"] <=
            row["first_input_ms"] < row["sorted_ms"] <= row["lifetime_ms"],
            "Invalid first action sequence")
    require(row["sorted_ms"] == round(row["first_input_ms"] +
            row["steps"]["sort_desc"]["observed_ms"], 3), "Wrong launch-to-sort duration")
    require(row["previous_unmatched_ms"] == (observed[-2][0] if len(observed) > 1 else None)
            and all(a[0] < b[0] for a, b in zip(observed, observed[1:]))
            and all(s[2] >= .7 for s in observed[:-1]) and 0 <= observed[-1][2] <= .7,
            "Initial content did not stop on first match")


def interaction(row):
    """Check a post-sort process interval against the action timestamps."""
    validate_tree(row, "interaction_load")
    load = row["interaction_load"]
    steps = row["steps"]
    sort = steps["sort_desc"]
    if "first_input_ms" in row:
        require(round(sort["sent_ms"], 3) == row["first_input_ms"], "Wrong first input timestamp")
    require(sort["sent_ms"] + sort["observed_ms"] <= load["start_ms"],
            "First sort overlapped the resource window")
    previous = load["start_ms"]
    for name in STEPS[1:]:
        step = steps[name]
        require(previous <= step["sent_ms"], "Action outside interaction interval: " + name)
        previous = step["sent_ms"] + step.get("observed_ms", 0)
    require(previous <= load["end_ms"], "Incomplete interaction interval")
    warnings = Counter()
    if not load["stable_processes"]:
        warnings["unstable interaction tree"] += 1
    if "unavailable" in load["gpu"]:
        warnings["no interaction GPU sample"] += 1
    if load["concurrent_compilers"]:
        warnings["compiler during interaction"] += 1
    return warnings


def validate(path, data, load_capture):
    rows = data["trials"]
    expected = []
    warnings = Counter()
    roles = ("baseline", "candidate")
    require(data["reference_commit"] == BASE and data["rounds"] > 0 and
            set(data["builds"]) == set(roles) and
            len(set(data["cases"])) == len(data["cases"]) and
            set(data["cases"]) <= {"archive", "large"}, "Unexpected paired scope")
    if data["diagnostic"]:
        require("statistics" not in data, "Diagnostic statistics must not enter a release comparison")
        warnings["diagnostic run only"] += 1
    else:
        require(data["statistics"] == summary(rows) and
                re.fullmatch("[0-9a-f]{64}", data["builds"]["candidate"]["build_json_sha256"]),
                "Missing build identity or inconsistent replay statistics")
    for case in data["cases"]:
        for rep in range(data["rounds"] + 1):
            expected.extend((case, rep, role) for role in (roles[::-1] if rep % 2 else roles))
    require([(r["case"], r["rep"], r["build"]) for r in rows] == expected,
            "Missing, duplicate or out-of-order paired trial")

    allowed = {f"{role}/{case}" for role in roles for case in data["cases"]}
    require(set(data.get("dark_references", {})) <= allowed, "Unexpected dark reference")
    surfaces = {}
    spacing, captures = [], 0
    references, images, fixtures, displays, labels = {}, {}, {}, {}, {}
    for row in rows:
        case, rep, role = row["case"], row["rep"], row["build"]
        require(row["exit"] == 0 and not row.get("forced_cleanup") and
                not row["children_after_grace"] and
                row["webview_instrumented"] == (rep == 0 and role == "baseline"),
                "Process or instrumentation mismatch")
        sha = row["archive_sha256"]
        require(re.fullmatch("[0-9a-f]{64}", sha) and fixtures.setdefault(case, sha) == sha,
                "Non-identical paired fixture")
        w = row["window"]
        view = [w[k] for k in ("monitor", "dpi", "hz", "client")]
        require(displays.setdefault(case, view) == view and w["client"][2:] == data["client"],
                "Mismatched paired display, DPI, refresh or size")
        if row["compilers_at_start"]:
            warnings["compiler present"] += 1
        require(("interaction_load" in row) == bool(rep and data.get("interaction_load")),
                "Unexpected or missing interaction measurement")
        if "interaction_load" in row:
            warnings.update(interaction(row))
        if rep:
            require(("sorted_ms" in row) == data.get("first_sort", False),
                    "Inconsistent first action mode")
            if data.get("first_sort"):
                first_response(row)
        names = ("initial", *STEPS)
        if not rep:
            surfaces[role, case] = dark_surfaces.references(path.parent, data, row)
        extra = {k for k, s in row["steps"].items() if "exact_dark" in s}
        require(extra <= ({"dark"} if rep else set()), "Unexpected alternate endpoint")
        require(list(row["steps"]) == list(names if not rep else STEPS) and
                set(row["captures"]) == (set(names) if rep <= 1 else extra), "Incomplete replay")
        for name in names:
            key = case, role, name
            step = row["steps"].get(name)
            if rep <= 1 or name in extra:
                entry = row["captures"][name]
                file = f"{case}-{role}-{rep:02d}-{name}.png"
                require(entry["path"] == file and re.fullmatch("[0-9a-f]{64}", entry["sha256"]),
                        "Unexpected paired image source")
                image = load_capture(path.parent / file, entry["sha256"])
                captures += 1
            if not rep:
                state = step["state"]
                if name in ("initial", "sort_desc", "dismiss", "search", "clear", "dark"):
                    require(state["first"] == first(name, case) and state["visible"] > 0,
                            "Unexpected first calibrated row")
                if name == "search":
                    require(state["visible"] == 1 and step["result_box"], "Missing search text")
                warnings.update(state.get("accessibility_findings", []))
                references[key] = step.get("event")
                if name == "initial" or name in PREPARATION:
                    images[key] = gray(image)
                    if name == "initial" and data.get("first_sort"):
                        labels[key] = signal_crop(image)
                else:
                    change = Transition(before, image, step.get("result_box"))
                    require(change.reference == step["reference"], "Calibration mask changed")
                    images[key] = change
                before = image
                continue
            if name != "initial":
                require(step["event"] == references[key], "Different replay input")
            if name == "initial" or name in PREPARATION:
                if rep == 1:
                    require(distance(images[key], gray(image)) <= 1.5, "Unexpected preparation")
                    if name == "initial" and data.get("first_sort"):
                        require(round(visual_difference(image, labels[key]), 4) ==
                                row["observations"][-1][2], "Wrong initial row pixels")
                continue
            if rep == 1 or name in extra:
                score = images[key].compare(image)
                require(score == step["readings"][-1][2],
                        "Saved pixels differ from reported transition")
                if name in extra:
                    approved = dark_surfaces.exact_match(surfaces[role, case], score, image)
                    require(approved and approved == step["exact_dark"] == entry["sha256"],
                            "Alternate endpoint differs from pinned untimed pixels")
            spacing.append(readings(step, verified_alternate=name in extra))
            require(step["observed_ms"] < row["lifetime_ms"], "Transition outside process lifetime")
    print("Paired UI", len(rows), "runs,", captures, "captures, observation gap ms",
          distribution(spacing))
    return warnings
