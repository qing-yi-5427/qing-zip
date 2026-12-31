"""Recompute the PID-specific GPU cross-check from a pinned diagnostic receipt."""
from __future__ import annotations

import argparse
from datetime import datetime
import json
import math
from pathlib import Path
import statistics
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import measure_gpu_window as driver
from classic_session import samples, session_span
from host import digest, require
from metrics import validate_tree


def inspect_interval(row, engine):
    raw = row["direct_gpu"]
    window = row["interaction_load"]
    pid = row["pid"]
    require(raw["pid"] == pid and raw["engine"] == engine and window["stable_processes"]
            and not window["concurrent_compilers"], "Unexpected PID, engine or job change")
    require(all([m["pid"] for m in window[stage]["members"]] == [pid]
                for stage in ("before", "after")), "Multiple owners of a native sample")
    original = window["gpu"]["counters"][f"pid_{pid}_{engine}"]
    require(window["seconds"] == raw["during_seconds"] > 0 and raw["before_seconds"] >= 0
            and raw["after_seconds"] >= 0 and math.isfinite(original) and original >= 0,
            "Invalid measurement interval")
    previous = total = 0.
    times = raw["samples"]
    require(len(times) >= 2, "No direct observation window")
    for value in times:
        end = value["seconds"]
        require(math.isfinite(end) and end > previous
                and all(math.isfinite(value[k]) and value[k] >= 0 for k in ("percent", "running")),
                "Invalid PDH observation")
        total += value["percent"] * (end - previous)
        previous = end
    extra = raw["before_seconds"] + raw["after_seconds"]
    require(abs(previous - window["seconds"] - extra) < 1e-6, "Missing interval coverage")
    # Report counter jumps separately. Infer a scale from the readings below
    # 100% in this window, without assuming a unit for the Running Time field.
    rates, ceiling = [], []
    for a, b in zip(times, times[1:]):
        duration = b["seconds"] - a["seconds"]
        change = b["running"] - a["running"]
        if 0 < b["percent"] < 100:
            rates.append(change / duration / b["percent"])
        elif b["percent"] >= 100:
            ceiling.append(dict(start=a["seconds"], end=b["seconds"], delta=change,
                                percent=b["percent"], units_per_second=change/duration))
    return dict(case=row["case"], rep=row["rep"], samples=len(times),
                original=original, weighted=total/previous, extra_seconds=extra,
                highest=max(t["percent"] for t in times),
                scale=statistics.median(rates) if rates else None, ceiling=ceiling,
                backwards=sum(b["running"] < a["running"] for a, b in zip(times, times[1:])))


def observers(folder, rows):
    sessions = folder / "session-observations.txt"
    compilers = folder / "compiler-observations.txt"
    if not sessions.exists() and not compilers.exists():
        return None
    stamp = datetime.fromisoformat
    start, end = stamp(rows[0]["started_utc"]), stamp(rows[-1]["ended_utc"])
    span = session_span(samples(sessions), start, end)
    events = compilers.read_text("utf-8-sig").splitlines()[1:]
    require(len(events) == 2 and "begin" in events[0] and "end" in events[1]
            and stamp(events[0].split()[0]) <= start < end <= stamp(events[-1].split()[0]),
            "Compiler activity or incomplete observer coverage")
    require(span["covered"] and len(span["flags"]) == 1 and span["max_gap_seconds"] < 2.5,
            "Session changed or observation gap")
    return dict(span=span, session_sha256=digest(sessions), compiler_sha256=digest(compilers))


def review(receipt, sha, prior):
    require(digest(receipt) == sha, "Receipt hash mismatch")
    data = json.loads(receipt.read_bytes())
    require(data["complete"] and data["diagnostic"] and not data.get("error")
            and data["observer"] == digest(Path(driver.__file__))
            and digest(prior) == data["prior_sha256"], "Wrong observer or source")
    original = json.loads(prior.read_bytes())
    require(original["complete"] and not original["diagnostic"]
            and data["engine"] == driver.target_engine(original)
            and all(data[k] == original[k] for k in ("builds", "monitors", "scripts", "cases",
                                                      "rounds", "client", "first_sort",
                                                      "interaction_load")), "Different pair")
    rows = data["trials"]
    expected = [(case, rep, build) for case in ("archive", "large") for rep in range(11)
                for build in (("candidate", "baseline") if rep % 2 else ("baseline", "candidate"))]
    require([(r["case"], r["rep"], r["build"]) for r in rows] == expected,
            "Missing, repeated or out-of-order run")
    archives = {r["case"]: r["archive_sha256"] for r in original["trials"]}
    checks = []
    for row in rows:
        require(not row["compilers_at_start"] and row["exit"] == 0
                and not row.get("forced_cleanup") and not row["children_after_grace"]
                and archives[row["case"]] == row["archive_sha256"], "Unexpected trial")
        for capture in row["captures"].values():
            image = receipt.parent / capture["path"]
            require(image.resolve().parent == receipt.resolve().parent
                    and digest(image) == capture["sha256"], "Mismatched capture")
        if row["rep"]:
            validate_tree(row, "interaction_load")
            if row["build"] == "candidate":
                checks.append(inspect_interval(row, data["engine"]))
    summary = {}
    for field in ("original", "weighted", "highest", "extra_seconds"):
        values = [v[field] for v in checks]
        summary[field] = dict(median=statistics.median(values), maximum=max(values))
    summary.update(samples=sum(v["samples"] for v in checks),
                   backwards=sum(v["backwards"] for v in checks),
                   max_gap=max(abs(v["original"] - v["weighted"]) for v in checks))
    return dict(receipt_sha256=sha, diagnostic=True, rows=checks, summary=summary,
                observers=observers(receipt.parent.parent, rows))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipt", required=True, type=Path)
    parser.add_argument("--sha256", required=True)
    parser.add_argument("--prior", required=True, type=Path)
    args = parser.parse_args()
    print(json.dumps(review(args.receipt, args.sha256, args.prior), indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
