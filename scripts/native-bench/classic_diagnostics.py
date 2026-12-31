"""Independent analysis of unmodified startup and CLI benchmark receipts."""
from __future__ import annotations

from collections import defaultdict
import math
import re

from PIL import Image, ImageChops

from classic_inputs import primary
from native_images import LEGACY_IMAGES, native_helpers
from cli_launch import OPERATIONS, phases
from host import require
from native_pair import measurements
from sensitivity import impact, instant, round_members, span
from verify import count_matches, count_text


def monitor(data, cli, watch):
    """Audit absolute UTC coverage, including calibration and setup gaps."""
    rows = data["trials"]
    runs = [row[k] for row in rows for k in OPERATIONS] if cli else rows
    start = previous = instant(data["started"])
    for run in runs:
        require("started_utc" in run and "ended_utc" in run, "Missing UTC process boundaries")
        first, last = span(run)
        duration = run["elapsed_ms" if cli else "tree_cleanup_ms"]
        require(previous <= first < last and 0 < duration <= (last - first).total_seconds() * 1000 + 1,
                "Conflicting process clocks or overlapping trials")
        previous = last
    kind = "cli" if cli else "gui"
    total = impact(kind, rows, watch)
    begin, end, windows = watch
    total["fully_watched"] &= begin <= start and previous <= end
    total["compiler_pids"] = sorted({pid for a, b, _, pid in windows if a <= previous and b >= start})
    groups = round_members(kind, rows)
    if not cli:
        groups[rows[0]["case"], 0] = rows[:2]
    details = {}
    for (case, rep), group in groups.items():
        result = impact(kind, group, watch)
        result["unaffected"] = (result["fully_watched"] and not result["compiler_names"] and
                                not result["compiler_pids"])
        details[f"{case}/{rep}"] = result
    return dict(**total, rounds=details, started_utc=start.isoformat(), ended_utc=previous.isoformat())


def count_overlap(mask, reference):
    overlap = ImageChops.darker(mask, reference).histogram()[255]
    union = ImageChops.lighter(mask, reference).histogram()[255]
    bbox = ImageChops.difference(mask, reference).getbbox()
    return dict(intersection=overlap, union=union, iou=overlap / union if union else None,
                different_pixels=union - overlap, local_bbox=list(bbox) if bbox else None,
                accepted=count_matches(mask, reference))


def compare_counts(folder, rows):
    references, results = {}, {}
    for row in rows:
        role, name = row["build"], row["name"]
        result = results[name] = dict(sha256=row["capture_sha256"])
        with Image.open(folder / (name + ".png")) as image:
            try:
                mask = count_text(image, role, row["window"])
            except RuntimeError as error:
                result.update(accepted=False, reason=str(error))
                continue
        if row["phase"] == "calibration":
            references[role] = mask
        if role not in references:
            result.update(accepted=False, reason="Missing usable calibration")
        else:
            result.update(count_overlap(mask, references[role]))
    return results


def observations(row):
    """Keep detection spacing separate from the cost of the probe itself.

    Reading the pixels precedes the delta calculation. Even a first successful
    sample cannot establish when rendering started or reached the monitor.
    """
    samples = row["observations"]
    require(row["resize_ms"] <= samples[0][0] and
            all(all(math.isfinite(x) for x in (end, cost, diff)) and
                cost > 0 and 0 <= diff <= 255 for end, cost, diff in samples),
            "Invalid capture cost, distance or observation ordering")
    matched, cost, _ = samples[-1]
    previous = row["previous_unmatched_ms"]
    return dict(hwnd_ms=row["hwnd_ms"], resize_ms=row["resize_ms"], matched_ms=matched,
                first_probe_ms=samples[0][0], probes=len(samples), matched_probe_cost_ms=cost,
                after_resize_ms=matched - row["resize_ms"],
                first_probe_match=int(previous is None),
                previous_gap_ms=matched - previous if previous is not None else None)


def gui_values(row, monitor_name):
    require(re.fullmatch("QzBench[0-9a-f]{32}", row["desktop"]) and
            row["webview_instrumented"] is False and row["pid"] > 0 and
            row["children_after_grace"] == [] and row["accounting"]["TotalProcesses"] > 0 and
            0 < row["lifetime_ms"] <= row["tree_cleanup_ms"], "Invalid desktop or Job receipt")
    require(("window" in row) == ("capture_sha256" in row), "Unbound GUI capture")
    if "window" in row:
        window = row["window"]
        expected = "Tauri Window" if row["build"] == "baseline" else "Zed::Window"
        require(window["monitor"] == monitor_name and window["hz"] == 160 and
                window["dpi"] == 144 and window["window_class"] == expected and
                re.fullmatch("[0-9a-f]{64}", row["capture_sha256"]), "Window or PNG binding changed")
    values = dict(peak_job_commit=row["peak_job_commit"], processes=row["accounting"]["TotalProcesses"])
    if row["case"] == "quick":
        require(row["verified_after_exit"] is True and "pending_name_samples" in row,
                "Missing post-exit quick extraction verification")
        values.update(all_paths_observed_ms=row["all_paths_observed_ms"],
                      outputs_verified_ms=row["outputs_verified_ms"])
        return values
    idle = row["idle"]
    require(0 < row["hwnd_ms"] <= row["resize_ms"] <= idle["start_ms"] and
            row["window"]["client"] == [0, 0, 1650, 1200] and
            idle["seconds"] >= 2.999 and "initial" in idle, "Short idle or invalid observation")
    if row["phase"] != "calibration":
        values.update(observations(row))
        require(values["matched_ms"] + 1999 <= idle["start_ms"], "Short settle interval")
    else:
        require(row["resize_ms"] + 6999 <= idle["start_ms"], "Short calibration")
    for key in ("private_bytes", "private_ws_bytes", "ws_bytes", "member_count"):
        values[key] = idle["after"][key]
    values.update(idle_core_percent=idle["core_percent"],
                  idle_gpu_max_engine_percent=(idle["gpu"].get("max_engine_percent")
                                               if idle["stable_processes"] else None))
    return values


def cli_values(run, images, cli_name):
    samples = run["samples"]
    names = sorted({name for sample in samples for name in sample["images"]})
    require("sampler_error" not in run and run["sampled_image_names"] == names and
            cli_name in names and set(names) <= images and run["resume_previous_count"] == 1,
            "Unexpected CLI image, launch, or incomplete sampler")
    previous = -1
    for sample in samples:
        members = sample["images"].values()
        require(previous < sample["elapsed_ms"] <= run["elapsed_ms"] and members and
                all(m["processes"] > 0 for m in members) and
                sum(m["processes"] for m in members) <= run["job_total_processes"],
                "Invalid sample interval or PID count")
        previous = sample["elapsed_ms"]
    result = {k: run[k] for k in ("elapsed_ms", "mib_per_second", "job_total_processes",
                                  "job_peak_private_commit_bytes", "system_cpu_percent")}
    for key in ("working_set_bytes", "private_working_set_bytes", "private_commit_bytes"):
        peak = max(sum(m[key] for m in sample["images"].values()) for sample in samples)
        field = "peak_sampled_" + key
        require(run[field] == peak > 0, "Sampled process peak differs from raw observations")
        result[field] = peak
    # phases() rejects competing compilers. Never clear a sample's compiler
    # markers to admit a launch decomposition.
    if run["compilers"]:
        boundaries = [run["launch_ms"][key] for key in ("before_create", "created_suspended",
                      "job_assigned", "before_resume", "resume_returned")]
        require(boundaries == sorted(boundaries) and all(0 <= value <= run["elapsed_ms"]
                for value in boundaries), "Invalid contaminated process clock")
    else:
        result.update({"launch_" + k + "_ms": v for k, v in phases(run).items() if k != "elapsed"})
    return result


def series(groups, review, invalid):
    """Statistics with run order preserved, optionally excluding whole rounds."""
    output = {}
    for key, pairs in groups.items():
        require(all(len(pair) == 2 and pair[0]["role"] != pair[1]["role"] for pair in pairs),
                "Unpaired observation")
        all_keys = set().union(*(r["values"] for pair in pairs for r in pair))
        clean = [pair for pair in pairs if pair[0]["id"] not in invalid
                 and review["rounds"][pair[0]["id"]]["unaffected"]]
        cohorts = {"all": pairs}
        if len(clean) != len(pairs):
            cohorts["unaffected_subset"] = clean
        result = output[key] = {}
        for label, cohort in cohorts.items():
            summary = result[label] = dict(rounds=[p[0]["id"] for p in cohort], metrics={})
            for field in sorted(all_keys):
                selected = [p for p in cohort if all(r["values"].get(field) is not None for r in p)]
                if selected:
                    values = measurements(selected, lambda r: r["values"][field])
                    values["rounds"] = [p[0]["id"] for p in selected]
                    summary["metrics"][field] = values
    return output


def details(path, data, cli, review, warnings, candidate_pin):
    rows = data["trials"]
    groups = defaultdict(list)
    invalid, counts = set(), {}
    if not cli:
        require(len(set(r["desktop"] for r in rows)) == len(rows), "Reused private desktop")
        if rows[0]["case"] in ("archive", "large"):
            counts = compare_counts(path.parent, rows)
            for row in rows:
                if not counts[row["name"]]["accepted"]:
                    warnings["item count region differs from calibration"] += 1
                    invalid.add(f"{row['case']}/{row['rep']}")
    device = primary(data["platform"])
    raw = []
    for i in range(0, len(rows), 2):
        pair = rows[i:i+2]
        case, rep = pair[0]["case"], pair[0]["rep"]
        key = f"{case}/{rep}"
        if cli:
            for row in pair:
                corpus = data["corpora"][case]
                if (row["produced_sha256"] != corpus["archive_sha256"] or
                        row["size"] != corpus["compressed_bytes"]):
                    warnings["created archive bytes changed"] += 1
                    invalid.add(key)
        for field in OPERATIONS if cli else (pair[0]["phase"],):
            measured = []
            for row in pair:
                role = row["build"]
                if cli:
                    layout = LEGACY_IMAGES if role == "baseline" else native_helpers(candidate_pin)
                    values = cli_values(row[field], set(data["builds"][role]["package"]), layout.cli)
                else:
                    values = gui_values(row, device)
                measured.append(dict(role=role, id=key, values=values))
            raw.append(dict(field=field, pair=measured))
            if rep:
                groups[f"{case}/{field}"].append(measured)
    return dict(counts=counts, raw=raw, comparisons=series(groups, review, invalid))
