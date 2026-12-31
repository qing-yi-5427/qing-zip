"""Offline validation of owned DXGI traces. No GUI, ETW or system queries."""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re

from benchmark import signal_crop, visual_difference
from host import digest, require
from metrics import distribution
from verify import read, validate_capture


def validate_stream(stream, hz, pids):
    require(stream["event"] in (42, 55, 178) and stream["pid"] in pids and
            stream["result"] in ("occluded", "success"), "Unknown PID or Present group")
    samples = stream["samples"]
    require(samples and all(t >= 0 and width >= 0 and 0 <= sync <= 4 for t, width, sync in samples),
            "Invalid Present records")
    intervals = [round(b[0] - a[0], 4) for a, b in zip(samples, samples[1:])]
    require(all(t >= 0 for t in intervals) and intervals == stream["intervals_ms"] and
            distribution(intervals) == stream["statistics"] and
            distribution(row[1] for row in samples) == stream["call_ms"] and
            sum(t > 2000 / hz for t in intervals) == stream["over_two_display_periods"] and
            sum(t > 50 for t in intervals) == stream["over_50ms"], "Changed Present statistics")
    return intervals


def validate_trace(row, hz, count, seen, *, visible=False):
    trace = row["trace"]
    require(re.fullmatch("QingBenchDXGI-[a-f0-9]{32}", trace["name"]) and trace["name"] not in seen
            and trace["provider"] == "ca11c036-0102-4a2d-a6ad-f03cfed5d3c9"
            and trace["stop_status"] == trace["events_lost"] == trace["buffers_lost"] == 0
            and trace["query_after_stop"] == 4201 and trace["confirmed_stopped"] is True,
            "Invalid or incomplete temporary trace")
    seen.add(trace["name"])
    pids = trace["pids"]
    require(1 <= len(pids) <= 8 and pids == sorted(map(int, trace["images"])) and
            trace["images"][str(row["pid"])] == "qing-zip.exe", "Changed Job process set")
    require(row["exit"] == 0 and not row.get("forced_cleanup") and not row["children_after_grace"],
            "Incomplete Job")
    if visible:
        require("desktop" not in row and "supervisor" in row, "Missing visible supervisor")
    else:
        require(re.fullmatch("QzBench[0-9a-f]{32}", row["desktop"]), "Missing private desktop")
    stamps = row["wheel_ms"]
    require(len(stamps) == count and stamps == sorted(stamps) and
            distribution(b-a for a, b in zip(stamps, stamps[1:])) == row["wheel_interval_ms"],
            "Changed wheel dispatch timing")
    passed = False
    occluded = 0
    events = Counter()
    for number, stream in enumerate(row["streams"], 1):
        require(stream["stream"] == number, "Unexpected stream numbering")
        validate_stream(stream, hz, pids)
        events[stream["event"]] += len(stream["samples"])
        if stream["result"] == "occluded":
            occluded += len(stream["samples"])
        elif len(stream["samples"]) >= 10:
            passed = True
    counts = row["counts"]
    require(occluded == counts.get("status_0x87a0001", 0), "Changed occlusion status")
    # A start recorded after the measured window can lack a corresponding end.
    # Every observed end must have been either counted or explicitly excluded.
    require(all(n <= min(counts[f"event_{kind}"], counts[f"event_{kind+1}"])
                for kind, n in events.items()), "Too many API samples")
    ends = sum(counts.get(f"event_{kind}", 0) for kind in (43, 56, 179))
    excluded = counts.get("outside_window", 0) + counts.get("test_present", 0)
    excluded += sum(n for k, n in counts.items() if k.startswith("status_") and k != "status_0x87a0001")
    require(ends == sum(events.values()) + excluded, "Missing API samples")
    require(passed == row.get("successful_stream", row.get("accepted")), "Incorrect acceptance")
    return passed


def validate_presents(source, paired):
    data = read(source)
    ui = read(paired)
    require(ui["complete"] and not ui["diagnostic"] and data["complete"] and
            data["paired_sha256"] == digest(paired) and data["platform"] == ui["platform"],
            "Missing or unrelated Release calibration")
    expected = []
    roles = list(data["builds"])
    require(roles in (["candidate"], ["candidate", "baseline"]) and data["rounds"] > 0,
            "Unexpected build order")
    require(all(ui["builds"][role] == data["builds"][role] for role in roles),
            "Different executable or package")
    for rep in range(1, data["rounds"]+1):
        order = roles if rep % 2 else reversed(roles)
        expected.extend((rep, role) for role in order)
    require([(r["rep"], r["build"]) for r in data["trials"]] == expected,
            "Missing, duplicated or reordered trial")
    calibration = {r["build"]: r for r in ui["trials"] if r["case"] == "large" and not r["rep"]}
    images, sessions = {}, set()
    for role in roles:
        initial = calibration[role]["captures"]["initial"]
        name = f"large-{role}-00-initial.png"
        require(initial["path"] == name, "Unexpected initial screenshot")
        images[role] = signal_crop(validate_capture(paired.parent / name, initial["sha256"]))
    groups = defaultdict(list)
    for (rep, role), row in zip(expected, data["trials"]):
        reference = calibration[role]
        require(row["archive_sha256"] == reference["archive_sha256"] and
                all(row["window"][k] == reference["window"][k]
                    for k in ("client", "dpi", "hz", "monitor")), "Different fixture or display")
        passed = validate_trace(row, row["window"]["hz"], data["wheel_ticks"], sessions)
        require(passed or data["diagnostic"] and
                any(len(s["samples"]) >= 10 for s in row["streams"]), "Insufficient samples")
        after = validate_capture(source.parent / f"{role}-{rep:02d}-scrolled.png", row["after_sha256"])
        require(row["row_change"] == visual_difference(after, images[role]) > .8,
                "Missing visible scroll or changed image metric")
        for stream in row["streams"]:
            # Never combine 42 and 178, or bridge frame intervals across launches.
            groups[role, stream["event"], stream["result"]].extend(stream["intervals_ms"])
    return groups, sessions


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--paired", type=Path, required=True)
    parser.add_argument("--presents", type=Path, required=True)
    parser.add_argument("--private", type=Path)
    args = parser.parse_args()
    groups, sessions = validate_presents(args.presents, args.paired)
    for key, values in sorted(groups.items()):
        print(*key, "call intervals (ms)", distribution(values))
    if args.private:
        from passive_checks import validate_private
        sample = json.loads(args.private.read_text(encoding='utf-8'))
        # Check historical guards against the archived build, not the current checkout.
        row = validate_private(sample, sample)
        ui = read(args.paired)
        archive = next(r["archive_sha256"] for r in ui["trials"] if r["case"] == "large")
        require(sample["build"] == ui["builds"]["candidate"] and sample["archive_sha256"] == archive,
                "Different private preflight build or fixture")
        hz = row["mode"]["hz"]
        passed = validate_trace(row, hz, round(hz * 1.5), sessions)
        gpu = row["gpu"]
        require(set(gpu["per_pid"]) <= {str(row["pid"])} and
                gpu["active_adapter_observed"] <= gpu["active_adapter_paths"] and
                gpu["observed"] <= gpu["queried"], "Unexpected GPU counter scope")
        print("private native HWND", hz, "Hz, first row", row["first_after"], "accepted", passed)
        print("GPU paths observed", gpu["observed"], "of", gpu["queried"])
    print(len(sessions), "stopped sessions. No physical display timing observed.")


if __name__ == "__main__":
    main()
