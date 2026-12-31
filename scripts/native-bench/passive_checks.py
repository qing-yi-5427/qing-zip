"""Pure receipt checks shared by the passive launcher and offline review."""
from __future__ import annotations

from datetime import datetime
from fractions import Fraction
import math
import re

from audit_present import validate_trace
from host import require
from owned_gpu import NAME, summarize
from passive import EXPECTED_STYLE
from visible_host import MAX_LIFETIME, MIN_IDLE_MS


def valid_digest(value):
    return isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value)


def validate_guards(row):
    for key in ("before", "ready", "after"):
        state = row[key]
        style = int(state["extended_style"], 16)
        require(0 <= style <= 0xffffffff and (style & EXPECTED_STYLE) == EXPECTED_STYLE and
                not style & 0x40008 and  # WS_EX_APPWINDOW | WS_EX_TOPMOST
                all(state.get(test) is True for test in
                    ("disabled", "noactivate", "not_topmost", "inactive", "visible")),
                "Missing or contradictory window guard")
    window = row["window"]
    left, top, right, bottom = window["rect"]
    x, y, width, height = window["client"]
    require(x == y == 0 and 0 < width <= right-left and 0 < height <= bottom-top and
            window["window_class"] == "Zed::Window" and window["monitor"] and window["dpi"] > 0,
            "Not a native window or invalid client bounds")
    mode = row["mode"]
    n, d = mode["signal_hz"]
    require(type(n) is type(d) is int and n > 0 and d > 0, "Invalid signal ratio")
    hz = Fraction(n, d)
    require(30 <= hz <= 500 and mode["hz"] == float(hz)
            and mode["period_ms"] == float(1000 / hz)
            and abs(window["hz"] - float(hz)) <= 1
            and len(mode["signal_pixels"]) == 2 and min(mode["signal_pixels"]) > 0
            and re.fullmatch(r"0x[0-9A-Fa-f]{8}_0x[0-9A-Fa-f]{8}", mode["active_luid"]),
            "Window and signal mode disagree")


def validate_gpu(row, descriptor):
    require(descriptor and valid_digest(descriptor["source_sha256"]), "Missing GPU reference")
    names = descriptor["engines"]
    require(0 < len(names) <= 256 and sorted(set(names)) == names and
            all(NAME.fullmatch(n) for n in names), "Unrecognized GPU reference")
    active = {n for n in names if NAME.fullmatch(n)[1].lower() == row["mode"]["active_luid"].lower()}
    gpu, pid = row["gpu"], row["pid"]
    require(active and "unavailable" not in gpu and set(gpu["per_pid"]) == {str(pid)}
            and 0 < gpu["seconds"] * 1000 <= row["lifetime_ms"]
            and row["wheel_ms"][-1] < gpu["seconds"] * 1000, "Missing or unbound GPU sample")
    counters = gpu["per_pid"][str(pid)]
    require(active <= counters.keys() and
            all(type(v) in (float, int) and math.isfinite(v) and v >= 0 for v in counters.values()),
            "Incomplete active GPU counters")
    result = summarize({(pid, name): value for name, value in counters.items()}, [pid], names)
    for key in ("queried", "observed", "by_engine", "complete_matrix", "max_engine_percent"):
        require(result[key] == gpu[key], "Different GPU aggregate " + key)
    require(gpu["matched"] == {str(pid): result["matched"][pid]} and
            gpu["active_adapter_observed"] == len(active) == gpu["active_adapter_paths"],
            "Incorrect GPU counter coverage")


def validate_observation(receipt, seen, *, visible):
    row = receipt["observation"]
    require(receipt["complete"] is True and "error" not in receipt and
            receipt["mode_name"] == ("visible" if visible else "private")
            and receipt["debug"] is False and valid_digest(receipt["archive_sha256"]),
            "Not a complete passive Release observation")
    require(type(row["pid"]) is int and 0 < row["pid"] <= 0xffffffff
            and row["trace"]["pids"] == [row["pid"]] and row["trace"]["buffers"] > 0
            and 0 < row["first_after"] < 100000 and row["loaded"]["other_count"] == 0
            and row["loaded"]["package"] == ["qing-zip.exe"], "Invalid passive Job")
    started = datetime.fromisoformat(receipt["started"])
    finished = datetime.fromisoformat(receipt["finished"])
    require(started.tzinfo and finished.tzinfo and
            0 < row["lifetime_ms"] <= (finished-started).total_seconds()*1000 + 1,
            "Invalid observation time")
    # The pre-ab7 private review predates the Job counters on both sides of ETW.
    if visible or "passive_checks.py" in receipt["scripts"]:
        trace = row["trace"]
        require(0 < trace["job_total_before"] == trace["job_total_after"],
                "Transient child in passive sample")
    validate_guards(row)
    hz = row["mode"]["hz"]
    accepted = validate_trace(row, hz, round(hz * 1.5), seen, visible=visible)
    require(all(math.isfinite(v) and 0 <= v < row["lifetime_ms"] for v in row["wheel_ms"])
            and all(b > a for a, b in zip(row["wheel_ms"], row["wheel_ms"][1:]))
            and all(type(v) is int and v >= 0 for v in row["counts"].values())
            and not any(k.startswith("status_") and k != "status_0x87a0001" for k in row["counts"]),
            "Invalid wheel timing or unexpected Present result")
    require(accepted or (not visible and any(
        s["result"] == "occluded" and len(s["samples"]) >= 10 for s in row["streams"])),
        "Insufficient Present samples")
    validate_gpu(row, receipt["gpu_reference"])
    if visible:
        guard = row["supervisor"]
        require(guard["min_idle_ms"] == MIN_IDLE_MS and guard["guard_tripped"] is False
                and 0 < guard["max_poll_ms"] <= 80 and row["lifetime_ms"] <= MAX_LIFETIME * 1000
                and guard["checks"] >= (row["wheel_ms"][-1]-row["wheel_ms"][0]) / 80 - 1,
                "Missing or ineffective visible supervisor")
    else:
        require("supervisor" not in row and row["webview_instrumented"] is False,
                "Invalid private desktop observation")
    return row


def validate_private(prior, data):
    require(not data["debug"] and prior["build"] == data["build"]
            and prior["scripts"] == data["scripts"] and prior["gpu_reference"] == data["gpu_reference"]
            and prior["archive_sha256"] == data.get("archive_sha256", prior["archive_sha256"]),
            "Preflight is stale or ineligible")
    return validate_observation(prior, set(), visible=False)


def validate_visible(prior, checksum, data):
    require(valid_digest(checksum) and data["preflight_sha256"] == checksum, "Wrong private receipt")
    expected = validate_private(prior, data)
    row = validate_observation(data, {expected["trace"]["name"]}, visible=True)
    require(datetime.fromisoformat(data["started"]) >= datetime.fromisoformat(prior["finished"])
            and row["mode"] == expected["mode"] and all(row["window"][key] == expected["window"][key]
                for key in ("client", "dpi", "monitor", "hz", "window_class")),
            "Display, client or chronology changed since preflight")
    return row
