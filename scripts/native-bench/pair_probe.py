"""Clock and Job evidence for private HWND semantic observations.

The last unsuccessful read may have begun before dispatch was processed. Its
start is a conservative lower bound. The first complete matching read gives
an upper bound, including message dispatch, scheduling and UIA overhead.
"""
from datetime import datetime, timedelta, timezone
import math
import time

from host import require
from metrics import job_memory, stable_members


def elapsed(app, now=None):
    return ((time.perf_counter() if now is None else now) - app.start) * 1000


def observe(w, sent, command, read, match, timeout):
    samples = []
    while time.perf_counter() - sent < timeout:
        begin = time.perf_counter()
        state = read(w.ax.snapshot())
        end = time.perf_counter()
        samples.append([(begin-sent)*1000, (end-sent)*1000, state])
        if match(state):
            return dict(command=command, sent_ms=elapsed(w.app, sent), readings=samples,
                        after_ms=samples[-2][0] if len(samples) > 1 else 0,
                        observed_ms=samples[-1][1], probes=len(samples),
                        probe_ms=samples[-1][1] - samples[-1][0])
        time.sleep(.003)
    raise TimeoutError(f"Missing UIA response for {command}: {samples[-1:]}")


def number(value):
    return type(value) in (int, float) and math.isfinite(value)


def verify_event(event, command, match, start, end, timeout):
    readings = event["readings"]
    sent = event["sent_ms"]
    require(event["command"] == command and number(sent) and start <= sent < end and
            readings and type(event["probes"]) is int and event["probes"] == len(readings),
            "Unexpected action, dispatch order or probe count")
    previous = 0
    for i, (begin, finish, state) in enumerate(readings):
        require(number(begin) and number(finish) and previous <= begin < finish and
                begin < timeout * 1000 + 1 and match(state) is (i == len(readings)-1),
                "Invalid observation or failure to stop at first hit")
        previous = finish
    begin, finish, _ = readings[-1]
    require(event["after_ms"] == (readings[-2][0] if len(readings) > 1 else 0) and
            event["observed_ms"] == finish and event["probe_ms"] == finish-begin and
            sent + finish <= end + .001, "Observation bracket differs from raw UIA reads")
    return sent + finish


def begin_job(app, row):
    row["memoryBefore"] = job_memory(app)
    row["privateBefore"] = row["memoryBefore"]["private_ws_bytes"]
    row["jobStartMs"] = elapsed(app)
    row["jobBefore"] = app.accounting()


def end_job(app, row):
    row["jobAfter"] = app.accounting()
    row["jobEndMs"] = elapsed(app)
    row["memoryAfter"] = job_memory(app)
    row["privateAfter"] = row["memoryAfter"]["private_ws_bytes"]
    a, b = row["jobBefore"], row["jobAfter"]
    row["jobCpuMs"] = sum(b[k]-a[k] for k in ("TotalKernelTime", "TotalUserTime"))/10_000
    row["process_starts"] = b["TotalProcesses"] - a["TotalProcesses"]
    require(row["process_starts"] == 0 and row["jobCpuMs"] >= 0 and
            app.pids() == [app.pid] and stable_members(row["memoryBefore"], row["memoryAfter"], a, b),
            "Unexpected process or counter during native dialog")


def verify_job(row, run):
    a, b = row["jobBefore"], row["jobAfter"]
    keys = ("TotalKernelTime", "TotalUserTime")
    start, end = row["jobStartMs"], row["jobEndMs"]
    require(number(start) and number(end) and 0 < start < end <= run["lifetime_ms"] + .001 and
            row["process_starts"] == 0 and a["ActiveProcesses"] == b["ActiveProcesses"] == 1 and
            1 <= a["TotalProcesses"] == b["TotalProcesses"] <= run["accounting"]["TotalProcesses"] and
            all(0 <= a[k] <= b[k] <= run["accounting"][k] for k in keys) and
            row["jobCpuMs"] == sum(b[k]-a[k] for k in keys) / 10_000,
            "Job activity differs from raw process accounting")
    before, after = row["memoryBefore"], row["memoryAfter"]
    require(before["elapsed_ms"] <= start + .001 and end <= after["elapsed_ms"] + .001 and
            0 < before["elapsed_ms"] < after["elapsed_ms"] <= run["lifetime_ms"] + .001 and
            stable_members(before, after, a, b), "Unstable dialog Job or memory window")
    launched = datetime(1601, 1, 1, tzinfo=timezone.utc) + timedelta(
        microseconds=before["members"][0]["created"] // 10)
    require(datetime.fromisoformat(row["started_utc"]) <= launched <=
            datetime.fromisoformat(row["ended_utc"]), "Job root created outside the trial")
    for suffix, snapshot in (("Before", before), ("After", after)):
        root, = snapshot["members"]
        require(root["pid"] == run["pid"] and root["image"].lower() == "qing-zip.exe" and
                root["created"] > 0 and row["private"+suffix] == root["private_ws_bytes"] and
                all(0 < root[k] == snapshot[k] for k in ("private_bytes", "private_ws_bytes", "ws_bytes"))
                and root["private_ws_bytes"] <= root["ws_bytes"] and
                root["private_bytes"] <= run["peak_job_commit"], "Incomplete Job memory evidence")
