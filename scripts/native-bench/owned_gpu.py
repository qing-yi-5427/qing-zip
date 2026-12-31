"""Exact PDH counters for verified Job PIDs. Never query a wildcard instance."""
from __future__ import annotations

from contextlib import contextmanager
import json
import math
import re
import time

import win32pdh

from host import digest, require
from metrics import job_memory

NAME = re.compile(r"luid_(0x[0-9A-Fa-f]{8}_0x[0-9A-Fa-f]{8})_phys_\d{1,2}_eng_\d{1,3}_engtype_[A-Za-z0-9_]{1,60}")


def reference(path):
    """Get reviewed adapter/engine suffixes from a prior isolated benchmark.

    Never reuse PIDs, queries or readings. A changed driver, adapter LUID or
    unsupported instance simply yields an unavailable measurement.
    """
    data = json.loads(path.read_text(encoding="utf-8"))
    names = set()
    for trial in data["trials"]:
        if trial.get("build") == "candidate":
            names.update(trial.get("idle", {}).get("gpu", {}).get("by_engine", {}))
    require(0 < len(names) <= 256 and all(NAME.fullmatch(n) for n in names),
            "Expected only recognized GPU engine suffixes in the candidate receipt")
    return dict(source_sha256=digest(path), engines=sorted(names))


def counter_path(pid, name):
    require(type(pid) is int and 0 < pid <= 0xffffffff and NAME.fullmatch(name),
            "Unsafe PDH counter")
    return rf"\GPU Engine(pid_{pid}_{name})\Utilization Percentage"


def summarize(values, pids, names):
    engines = {}
    hits = {pid: 0 for pid in pids}
    valid = {}
    for (pid, key), usage in values.items():
        require(pid in hits and key in names, "Unrequested GPU counter")
        if not math.isfinite(usage) or usage < 0:
            continue
        engines[key] = engines.get(key, 0.) + usage
        hits[pid] += 1
        valid.setdefault(pid, {})[key] = usage
    result = dict(queried=len(pids)*len(names), observed=sum(hits.values()),
                  per_pid=valid, matched=hits, by_engine=engines)
    if not engines:
        result["unavailable"] = "No matching Job PID counters"
    else:
        result["max_engine_percent"] = max(engines.values())
        result["complete_matrix"] = result["queried"] == result["observed"]
    return result


@contextmanager
def counters(app, descriptor, timing, report):
    if not descriptor:
        report["unavailable"] = "No reviewed engine reference"
        yield
        return
    names = descriptor["engines"]
    active = {name for name in names if NAME.fullmatch(name)[1].lower() == timing["active_luid"].lower()}
    if not active:
        report["unavailable"] = "Signal adapter not found in reviewed references"
        yield
        return
    members = job_memory(app)["members"]
    pids = sorted(m["pid"] for m in members)
    require(pids == app.pids() and 1 <= len(pids) <= 8, "Unexpected GPU sampling Job")
    handles = {}
    query = None
    try:
        try:
            query = win32pdh.OpenQuery()
            for pid in pids:
                for name in names:
                    handles[pid, name] = win32pdh.AddEnglishCounter(query, counter_path(pid, name))
            require(app.pids() == pids, "Job changed before GPU sampling")
            win32pdh.CollectQueryData(query)
        except win32pdh.error as error:
            report.update(unavailable=f"PDH initialization: {error.args[0]}")
        start = time.perf_counter()
        yield
        if "unavailable" in report:
            return
        require(app.pids() == pids, "Job changed during GPU sampling")
        try:
            win32pdh.CollectQueryData(query)
            report["seconds"] = time.perf_counter() - start
            readings = {}
            for key, counter in handles.items():
                try:
                    _, value = win32pdh.GetFormattedCounterValue(counter, win32pdh.PDH_FMT_DOUBLE)
                    readings[key] = value
                except win32pdh.error:
                    pass
            report.update(summarize(readings, pids, names))
            report["active_adapter_paths"] = len(active)
            report["active_adapter_observed"] = len(active.intersection(report["by_engine"]))
        except win32pdh.error as error:
            report.update(unavailable=f"PDH collection: {error.args[0]}")
    finally:
        if query is not None:
            win32pdh.CloseQuery(query)
