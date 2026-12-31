"""Measurement primitives shared by Release GUI and shell trials."""
from __future__ import annotations

import ctypes as c
from ctypes import wintypes as w
from contextlib import contextmanager
import math
import platform
import re
import runpy
import statistics
import sys
import time

import win32api
import win32pdh

from host import SCRIPTS, display_modes, ms, require


# Reuse the same Win32 counters as the CLI process-tree benchmark.
cli_metrics = runpy.run_path(str(SCRIPTS / "archive_process_metrics.py"))
Counters = cli_metrics["MemoryCounters"]
kernel = cli_metrics["win32"]()
kernel.IsProcessInJob.argtypes = [w.HANDLE, w.HANDLE, c.POINTER(w.BOOL)]
kernel.IsProcessInJob.restype = w.BOOL


def distribution(values):
    """P95/P99 use nearest rank. Keep count and raw observations nearby."""
    seq = sorted(values)
    if not seq:
        return None
    return dict(n=len(seq), median=statistics.median(seq),
                p95=seq[math.ceil(.95 * len(seq)) - 1],
                p99=seq[math.ceil(.99 * len(seq)) - 1], maximum=seq[-1])


def platform_info():
    import os
    import winreg

    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,
                        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") as key:
        cpu = winreg.QueryValueEx(key, "ProcessorNameString")[0].strip()
    return dict(os=platform.platform(), python=sys.version.split()[0],
                cpu=cpu, logical_cores=os.cpu_count(),
                graphics=win32api.EnumDisplayDevices(None, 0).DeviceString,
                displays=display_modes())


def job_memory(app):
    """Take a stable snapshot of *all* active job members, never a partial sum."""
    for _ in range(8):
        members = app.pids()
        require(app.pid in members, "Missing GUI root in job membership")
        rows = []
        for pid in members:
            handle = kernel.OpenProcess(0x1000, False, pid)  # QUERY_LIMITED_INFORMATION
            if not handle:
                break
            try:
                owned = w.BOOL()
                if not kernel.IsProcessInJob(handle, int(app.job), c.byref(owned)) or not owned.value:
                    break
                identity = cli_metrics["process_identity"](kernel, handle)
                if not identity:
                    break
                data = Counters()
                data.size = c.sizeof(data)
                if not kernel.K32GetProcessMemoryInfo(handle, c.byref(data), data.size):
                    break
                rows.append(dict(pid=pid, image=identity[1].name, created=identity[0],
                                 private_bytes=data.private_commit,
                                 private_ws_bytes=data.private_working_set,
                                 ws_bytes=data.working_set))
            finally:
                kernel.CloseHandle(handle)
        if len(rows) == len(members) and members == app.pids():
            return dict(members=rows, member_count=len(rows), elapsed_ms=ms(app.start),
                        **{name: sum(row[name] for row in rows)
                           for name in ("private_bytes", "private_ws_bytes", "ws_bytes")})
        time.sleep(.02)
    raise RuntimeError("Could not obtain an unchanged and fully sampled job process tree")


def competing_compilers():
    return sorted(cli_metrics["process_parents"](kernel)[1])


@contextmanager
def gpu_sample():
    """Collect per-engine usage. Empty/no PID counters are not evidence of 0%."""
    report = {}
    query = None
    try:
        query = win32pdh.OpenQuery()
        counter = win32pdh.AddEnglishCounter(query, r"\GPU Engine(*)\Utilization Percentage")
        win32pdh.CollectQueryData(query)
        first = time.perf_counter()
    except win32pdh.error as error:
        report.update(unavailable=str(error))

    def finish(pids):
        if "unavailable" in report:
            return
        try:
            win32pdh.CollectQueryData(query)
            report["seconds"] = time.perf_counter() - first
            values = win32pdh.GetFormattedCounterArray(counter, win32pdh.PDH_FMT_DOUBLE)
            engines, counters = {}, {}
            for label, usage in values.items():
                m = re.fullmatch(r"pid_(\d+)_(.+)", label)
                if m and int(m[1]) in pids:
                    counters[label] = usage
                    engines[m[2]] = engines.get(m[2], 0.0) + usage
            if not engines:
                report["unavailable"] = "No matching process counters"
            else:
                report.update(counters=counters, by_engine=engines,
                              max_engine_percent=max(engines.values()))
        except win32pdh.error as error:
            report.update(unavailable=str(error))

    try:
        yield report, finish
    finally:
        if query is not None:
            win32pdh.CloseQuery(query)


def stable_members(before, after, initial, final):
    def identity(snapshot):
        return {(row["pid"], row["created"]) for row in snapshot["members"]}

    return (initial["TotalProcesses"] == final["TotalProcesses"] and
            initial["ActiveProcesses"] == before["member_count"] and
            final["ActiveProcesses"] == after["member_count"] and
            identity(before) == identity(after))


@contextmanager
def process_interval(app):
    """Time a single activity between snapshots, without polling inside it."""
    report = {}
    before = job_memory(app)
    compilers = set(competing_compilers())
    with gpu_sample() as (gpu, finish_gpu):
        start = time.perf_counter()
        initial = app.accounting()
        yield report
        final = app.accounting()
        end = time.perf_counter()
        after = job_memory(app)
        finish_gpu({row["pid"] for row in before["members"] + after["members"]})
    compilers.update(competing_compilers())
    cpu_s = sum(final[k] - initial[k] for k in ("TotalKernelTime", "TotalUserTime")) / 1e7
    report.update(before=before, after=after, seconds=end-start,
                  start_ms=(start-app.start)*1000, end_ms=(end-app.start)*1000,
                  initial=initial, final=final,
                  cpu_seconds=cpu_s, core_percent=cpu_s*100/(end-start), gpu=gpu,
                  concurrent_compilers=sorted(compilers),
                  stable_processes=stable_members(before, after, initial, final))


def idle(app, duration):
    with process_interval(app) as result:
        time.sleep(duration)
    return result


def validate_tree(row, key="idle"):
    sample = row[key]
    identities = []
    for stage in ("before", "after"):
        snapshot = sample[stage]
        members = snapshot["members"]
        roles = [m["image"].lower() for m in members]
        pids = {m["pid"] for m in members}
        require(row["pid"] in pids and len(pids) == len(members) == snapshot["member_count"],
                "Incomplete or duplicated job member")
        require(("msedgewebview2.exe" in roles) == (row["build"] == "baseline"),
                "Unexpected WebView2 in process tree")
        for field in ("private_bytes", "private_ws_bytes", "ws_bytes"):
            require(snapshot[field] == sum(m[field] for m in members) > 0,
                    f"Inconsistent {stage} job {field}")
        identities.append({(m["pid"], m["created"]) for m in members})
    if sample["stable_processes"]:
        require(identities[0] == identities[1], "Process identity changed during stable sample")
    require(sample["seconds"] > 0 and sample["cpu_seconds"] >= 0 and
            abs(100 * sample["cpu_seconds"] / sample["seconds"] - sample["core_percent"]) < 1e-6,
            "Invalid Job CPU sample")
    # Older idle records did not retain the raw accounting endpoints.
    if key != "idle" or "initial" in sample:
        start, end = sample["start_ms"], sample["end_ms"]
        before, after = sample["before"], sample["after"]
        initial, final = sample["initial"], sample["final"]
        require(before["elapsed_ms"] <= start + .01 and start < end <= after["elapsed_ms"] + .01
                and after["elapsed_ms"] <= row["lifetime_ms"] + .01
                and abs(end - start - sample["seconds"] * 1000) < .001,
                "Invalid Job sampling interval")
        require(stable_members(before, after, initial, final) == sample["stable_processes"],
                "Job stability classification differs from raw counters")
        keys = ("TotalKernelTime", "TotalUserTime")
        require(all(0 <= initial[k] <= final[k] <= row["accounting"][k] for k in keys)
                and sample["cpu_seconds"] == sum(final[k] - initial[k] for k in keys) / 1e7,
                "Job CPU counters disagree")
    gpu = sample["gpu"]
    if "unavailable" not in gpu:
        if "initial" in sample:
            require(gpu["seconds"] > 0, "Missing GPU sampling interval")
            pids = {pid for processes in identities for pid, _ in processes}
            totals = {}
            for label, usage in gpu["counters"].items():
                match = re.fullmatch(r"pid_(\d+)_(.+)", label)
                require(match and int(match[1]) in pids and math.isfinite(usage) and usage >= 0,
                        "Unexpected GPU process or counter")
                totals[match[2]] = totals.get(match[2], 0.0) + usage
            require(totals == gpu["by_engine"], "GPU totals differ from member counters")
        values = gpu["by_engine"].values()
        require(gpu["by_engine"] and all(math.isfinite(v) and v >= 0 for v in values)
                and gpu["max_engine_percent"] == max(values),
                "Invalid busiest GPU engine")
