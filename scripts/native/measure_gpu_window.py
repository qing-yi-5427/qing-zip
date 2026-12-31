"""Diagnose a large GPU reading in an already reviewed paired UI receipt.

Run separately from release timings. Query only the candidate Job's own
single PID and only the busiest 3D engine reported by the original run.
The paired driver retains its normal aggregate reading for comparison.
"""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import json
import math
from pathlib import Path
import sys
from threading import Event
import time
from unittest.mock import patch

import win32pdh as pdh

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts/native-bench"))
import paired_ui as paired
from host import digest, require, temporary_data
from metrics import process_interval
from owned_gpu import NAME, counter_path


def target_engine(data):
    rows = [row for row in data["trials"] if row["build"] == "candidate" and row["rep"]]
    require(len(rows) == len(data["cases"]) * data["rounds"], "Missing candidate runs")
    readings = {}
    for row in rows:
        window = row["interaction_load"]
        require(window["stable_processes"], "Unstable candidate sample")
        for key, value in window["gpu"]["by_engine"].items():
            if NAME.fullmatch(key) and key.endswith("_engtype_3D") and math.isfinite(value):
                readings[key] = max(value, readings.get(key, 0))
    require(readings and max(readings.values()) > 0, "No measurable 3D engine")
    return max(readings, key=readings.get)


def watch(pid, engine, ready, stop):
    """Each counter belongs to a specific PID. Preserve errors, never fill gaps."""
    handle = pdh.OpenQuery()
    try:
        path = counter_path(pid, engine)
        percent = pdh.AddEnglishCounter(handle, path)
        total = pdh.AddEnglishCounter(handle, path.rsplit("\\", 1)[0] + r"\Running Time")
        pdh.CollectQueryData(handle)
        start = time.perf_counter()
        ready.set()
        samples = []
        while True:
            final = stop.wait(.125)
            pdh.CollectQueryData(handle)
            when = time.perf_counter()
            sample = {"seconds": when - start}
            for name, counter in (("percent", percent), ("running", total)):
                try:
                    kind, value = pdh.GetFormattedCounterValue(counter, pdh.PDH_FMT_DOUBLE)
                    if math.isfinite(value) and value >= 0:
                        sample[name] = value
                        sample[name + "_kind"] = kind
                except pdh.error as error:
                    sample[name + "_error"] = error.args[0]
            samples.append(sample)
            if final:
                return dict(pid=pid, engine=engine, start=start, samples=samples)
    finally:
        pdh.CloseQuery(handle)


@contextmanager
def measured(app, row, engine):
    if row["build"] != "candidate":
        with process_interval(app) as report:
            yield report
        return
    pids = app.pids()
    require(pids == [row["pid"]], "Only a single stable native Job can be probed")
    ready, stop = Event(), Event()
    with ThreadPoolExecutor(max_workers=1) as pool:
        future = pool.submit(watch, pids[0], engine, ready, stop)
        try:
            if not ready.wait(3):
                future.result(timeout=1)
                raise RuntimeError("PDH startup timeout")
            with process_interval(app) as report:
                yield report
        finally:
            stop.set()
        sample = future.result(timeout=5)
    require(app.pids() == pids and report["stable_processes"], "Candidate Job changed")
    start = app.start + report["start_ms"] / 1000
    sample["before_seconds"] = start - sample.pop("start")
    sample["during_seconds"] = report["seconds"]
    sample["after_seconds"] = (sample["samples"][-1]["seconds"]
                               - sample["before_seconds"] - sample["during_seconds"])
    row["direct_gpu"] = sample


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("baseline", "candidate", "prior", "out"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--sha256", required=True)
    args = parser.parse_args()
    prior = args.prior.resolve()
    out = args.out.absolute()
    base = ROOT / "evidence/baseline"
    require(out.resolve() == out and out.name == "ui" and out.parent.parent == base
            and prior.parent.parent.parent == base and prior.parent.name == "ui"
            and prior.name == "paired.json", "Expected private bench directories")
    require(digest(prior) == args.sha256, "Wrong prior receipt")
    old = json.loads(prior.read_bytes())
    require(old["complete"] and not old["diagnostic"] and old["first_sort"]
            and old["interaction_load"] and old["cases"] == ["archive", "large"]
            and old["client"] == [1650, 1200] and old["rounds"] == 10,
            "Expected a completed two-scene release pair")
    engine = target_engine(old)

    def verify():
        require(paired.binding(args.baseline) == old["builds"]["baseline"]
                and paired.build_binding(args.candidate, False) == old["builds"]["candidate"],
                "Different release pair")
        require(paired.measurement_sources() == old["scripts"] and digest(prior) == args.sha256,
                "Benchmark or receipt changed")

    verify()
    data = {key: old[key] for key in ("cases", "client", "rounds", "builds", "scripts",
                                     "first_sort", "interaction_load", "reference_commit")}
    # Use the current calibration alone. Alternate dark references are only
    # available to the release benchmark, not to a diagnostic capture.
    args.client, args.rounds = old["client"], old["rounds"]
    args.first_sort = args.interaction_load = True
    data.update(complete=False, diagnostic=True, engine=engine, prior_sha256=args.sha256,
                observer=digest(Path(__file__)), trials=[], monitors=paired.display_modes(),
                scope="Supplemental GPU observations only. Additional queries perturb timing.")
    # Win32 rectangles are tuples in memory and arrays in the prior JSON.
    require(json.loads(json.dumps(data["monitors"])) == old["monitors"], "Monitor layout changed")
    out.mkdir(exist_ok=False)

    def interval(app):
        return measured(app, data["trials"][-1], engine)

    try:
        with temporary_data() as root, patch.object(paired, "process_interval", interval):
            for case in data["cases"]:
                paired.run_case(root, out, case, args, data)
        verify()
        data["complete"] = True
    except Exception as error:
        data["error"] = repr(error)
        raise
    finally:
        paired.save(out, data)
    print("Diagnostic only", digest(out / "paired.json"))


if __name__ == "__main__":
    main()
