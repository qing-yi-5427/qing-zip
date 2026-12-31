"""Post-run sensitivity check. Keep every original observation and whole A/B rounds.

Run verify.py on the source receipts first. Never use the subset to mark a
contaminated measurement window clean. This tool starts no applications.
"""
from __future__ import annotations

import argparse
from collections import defaultdict
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path

import benchmark
from host import digest, require
import paired_ui
import throughput
from verify import read


def instant(value):
    stamp = datetime.fromisoformat(value)
    require(stamp.tzinfo is not None, "A UTC offset is required")
    return stamp.astimezone(timezone.utc)


def compiler_windows(path):
    lines = path.read_text(encoding="utf-8-sig").splitlines()
    require(lines and lines[0] == "utc action name pid started_utc", "Unexpected log header")
    start, stop, windows, active = None, None, [], {}
    last = None
    for line in lines[1:]:
        sample, action, *identity = line.split()
        now = instant(sample)
        require(not stop and (last is None or last <= now), "Observation clock moved backwards")
        if action == "begin":
            require(start is None and not identity, "Repeated observation start")
            start = now
        elif action == "end":
            require(start and now > start and not identity, "Invalid observation end")
            stop = now
        else:
            require(start and len(identity) == 3, "Incomplete observation")
            image, pid, creation = identity
            key = image.lower(), int(pid), creation
            if action == "observed":
                require(key not in active, "Repeated start for an active compiler")
                # The poll is timestamped just before enumerating processes.
                # Use the prior observation if the compiler vanished before
                # its start time could be queried.
                active[key] = min(instant(creation), now) if creation != "-" else last
            elif action == "no-longer-visible":
                require(key in active, "Missing compiler start")
                windows.append((active.pop(key), now, *key[:2]))
            else:
                raise ValueError("Unexpected observation " + action)
        last = now
    require(start and stop, "Observation file is still open or incomplete")
    windows.extend((created, stop, *key[:2]) for key, created in active.items())
    return start, stop, windows


def span(row):
    if "started_utc" in row:
        first, last = instant(row["started_utc"]), instant(row["ended_utc"])
    elif "idle" in row:
        # Win32 GetProcessTimes uses 100-nanosecond ticks since 1601 UTC.
        # Cleanup time includes CreateProcess, so this end is conservative.
        own, = (p for p in row["idle"]["after"]["members"] if p["pid"] == row["pid"])
        first = datetime(1601, 1, 1, tzinfo=timezone.utc) + timedelta(
            microseconds=own["created"] // 10)
        last = first + timedelta(milliseconds=row["tree_cleanup_ms"])
    else:
        return None
    require(last > first, "Empty process interval")
    return first, last


def round_members(kind, rows):
    require(kind in ("gui", "paired", "cli"), "Unknown measurement type")
    groups = defaultdict(list)
    for row in rows:
        if row["rep"] == 0:
            continue
        groups[row["case"], row["rep"]].append(row)
    phases = ("fresh", "warm") if kind == "gui" else (None,)
    expected = [(role, phase) for role in ("baseline", "candidate") for phase in phases]
    for key, group in groups.items():
        require(sorted((r["build"], r.get("phase")) for r in group) == sorted(expected),
                "Round lacks an intact baseline and candidate pair")
    return groups


def impact(kind, rows, watch):
    start, stop, windows = watch
    runs = [row[k] for row in rows for k in ("create", "test", "extract")] if kind == "cli" else rows
    names, intervals = set(), []
    for run in runs:
        for events in (run.get("compilers_at_start"), run.get("compilers"),
                       run.get("idle", {}).get("concurrent_compilers"),
                       run.get("interaction_load", {}).get("concurrent_compilers")):
            names.update(events or [])
        if interval := span(run):
            intervals.append(interval)
    covered, overlapping = False, set()
    if intervals:
        first = min(t[0] for t in intervals)
        last = max(t[1] for t in intervals)
        covered = len(intervals) == len(runs) and start <= first and last <= stop
        overlapping.update(pid for opened, ended, _, pid in windows
                           if first <= ended and opened <= last)
    return dict(fully_watched=covered, compiler_names=sorted(names), compiler_pids=sorted(overlapping))


def assess(kind, rows, watch):
    kept, details = [], defaultdict(dict)
    for (case, rep), members in round_members(kind, rows).items():
        outcome = impact(kind, members, watch)
        clear = not outcome["compiler_names"] and not outcome["compiler_pids"]
        details[case][str(rep)] = dict(**outcome, no_overlap_observed=clear)
        if clear:
            kept.extend(members)
    summarize = {"gui": benchmark.summary, "paired": paired_ui.summary, "cli": throughput.summary}[kind]
    return dict(rounds=details, subset=summarize(kept))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path, required=True)
    parser.add_argument("--gui", type=Path, nargs="+", default=[])
    parser.add_argument("--paired", type=Path, nargs="+", default=[])
    parser.add_argument("--cli", type=Path, nargs="+", default=[])
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    watch = compiler_windows(args.log)
    sources = {}
    for kind in ("gui", "paired", "cli"):
        for path in getattr(args, kind):
            data = read(path)
            require(not data.get("diagnostic"), "Unexpected diagnostic measurement")
            key = path.parent.name + "/" + path.name
            require(key not in sources, "Repeated receipt name")
            result = assess(kind, data["trials"], watch)
            sources[key] = dict(sha256=digest(path), **result)
            for case, details in result["rounds"].items():
                retained = [k for k, record in details.items() if record["no_overlap_observed"]]
                watched = sum(r["fully_watched"] for r in details.values())
                print(key, case, "retained", ",".join(retained) or "-", "watched", watched)
    require(sources, "Supply one or more completed benchmark receipts")
    with args.out.open("x", encoding="utf-8") as file:
        json.dump(dict(log_sha256=digest(args.log), compiler_windows=len(watch[2]),
                       starts=watch[0].isoformat(), ends=watch[1].isoformat(),
                       sources=sources), file, indent=2)


if __name__ == "__main__":
    main()
