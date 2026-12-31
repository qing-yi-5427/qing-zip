"""Measure successful DXGI Present submissions during a private continuous scroll.

These are application calls. Neither DWM nor physical screen presentation is observed.
"""
from __future__ import annotations

import argparse
from collections import Counter
from datetime import datetime, timezone
import json
from pathlib import Path
import time

import win32api
import win32con
import win32gui

from benchmark import binding, fixture, signal_crop, visual_difference, wait_content
from dxgi_trace import events, tracing
from host import digest, private_app, require, temporary_data
from inputs import WindowInput
from metrics import competing_compilers, distribution, platform_info
from paired_ui import build_binding
from verify import read, validate_capture


def analyze(records, start, end, refresh):
    """Pair by thread and API, keep chains, results and APIs independent."""
    pending, chains, counts = {}, {}, Counter()
    for stamp, pid, tid, kind, fields in sorted(records, key=lambda r: r[0]):
        begin = kind in (42, 55, 178)
        key = (pid, tid, kind if begin else kind-1)
        counts[f"event_{kind}"] += 1
        if begin:
            require(key not in pending, "Missing paired DXGI stop")
            pending[key] = stamp, fields
            continue
        if key not in pending:
            require(stamp < start, "Stop without a matching Present")
            counts["outside_window"] += 1
            continue
        when, payload = pending.pop(key)
        if not start <= when <= end:
            counts["outside_window"] += 1
            continue
        flags = payload.get("Flags", payload.get("dwFlags"))
        status = fields.get("Result", fields.get("m_Ret"))
        chain = payload.get("pIDXGISwapChain", payload.get("pThis"))
        require(None not in (flags, status, chain) and when <= stamp, "Invalid DXGI fields")
        if flags & 1:  # DXGI_PRESENT_TEST is not a displayed frame.
            counts["test_present"] += 1
            continue
        if status != 0:
            counts[f"status_{status:#x}"] += 1
        if status not in (0, 0x087a0001):
            continue
        # Do not write process addresses into the receipt.
        samples = chains.setdefault((pid, kind - 1, chain, status), [])
        samples.append([round((when-start)/10000, 4), round((stamp-when)/10000, 4),
                        payload["SyncInterval"]])
    require(all(t > end or t < start for t, _ in pending.values()),
            "Unterminated measured Present")
    streams = []
    for number, ((pid, event, _, status), samples) in enumerate(chains.items(), 1):
        intervals = [round(b[0] - a[0], 4) for a, b in zip(samples, samples[1:])]
        streams.append(dict(pid=pid, stream=number, event=event, samples=samples,
                            result="occluded" if status else "success",
                            intervals_ms=intervals, statistics=distribution(intervals),
                            call_ms=distribution(v[1] for v in samples),
                            over_two_display_periods=sum(t > 2000/refresh for t in intervals),
                            over_50ms=sum(t > 50 for t in intervals)))
    return dict(counts=counts, streams=streams)


def scroll(ctrl, hz, count):
    """Dispatch wheel ticks to one verified client, without moving the pointer."""
    ctrl._verify()
    _, _, width, height = win32gui.GetClientRect(ctrl.target)
    point = win32gui.ClientToScreen(ctrl.target, (width // 2, height // 2))
    lparam = win32api.MAKELONG(*(v & 0xffff for v in point))
    wparam = win32api.MAKELONG(0, (-120) & 0xffff)
    stamps = []
    origin = time.perf_counter()
    start = time.time_ns() // 100
    for _ in range(count):
        ctrl._verify()
        win32gui.PostMessage(ctrl.target, win32con.WM_MOUSEWHEEL, wparam, lparam)
        stamps.append(round((time.perf_counter()-origin) * 1000, 4))
        # Keep a late wake-up from flooding the receiver with catch-up events.
        time.sleep(max(.0005, 1/hz - (time.perf_counter()-origin-stamps[-1]/1000)))
    end = time.time_ns() // 100
    require(abs((end-start)/1e7 - (time.perf_counter()-origin)) < .01, "Clock adjustment")
    return start, end, stamps


def trial(ui, reference, app, row, out, count, diagnostic):
    role = row["build"]
    hwnd = app.hwnd()
    WindowInput(app, hwnd).resize(*ui["client"])
    geometry = row["window"] = app.info(hwnd)
    expected = next(r for r in ui["trials"] if not r["rep"] and r["case"] == "large"
                    and r["build"] == role)
    require(expected["archive_sha256"] == row["archive_sha256"] and all(
        geometry[k] == expected["window"][k] for k in ("monitor", "dpi", "hz")) and
        list(geometry["client"][2:]) == ui["client"], "Different screen or test input")
    template = expected["captures"]["initial"]
    path = reference.parent / f"large-{role}-00-initial.png"
    require(path.name == template["path"], "Unexpected reference")
    initial = validate_capture(path, template["sha256"])
    wait_content(app, hwnd, signal_crop(initial), row)
    time.sleep(.4)
    ctrl = WindowInput(app, hwnd, webview=role == "baseline")
    hz = geometry["hz"]
    require(30 <= hz <= 500, "Unsupported refresh rate")
    output = row["trace"] = {}
    with tracing(app, hwnd, output) as file:
        time.sleep(.2)
        start, end, stamps = scroll(ctrl, hz, count)
        time.sleep(.35)
    rows = events(file, output["pids"])
    row["wheel_ms"] = stamps
    row["wheel_interval_ms"] = distribution([b-a for a, b in zip(stamps, stamps[1:])])
    row.update(analyze(rows, start, end, hz))
    last = app.capture(hwnd)
    image = out / f"{role}-{row['rep']:02d}-scrolled.png"
    last.save(image)
    row["after_sha256"] = digest(image)
    row["row_change"] = visual_difference(last, signal_crop(initial))
    require(row["row_change"] > .8, "No meaningful change to the visible archive names")
    row["successful_stream"] = any(s["result"] == "success" and len(s["samples"]) >= 10
                                   for s in row["streams"])
    require(row["successful_stream"] or (diagnostic and any(
        len(stream["samples"]) >= 10 for stream in row["streams"])),
            "Too few successful Present samples")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--paired", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--count", type=int, default=320)
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument("--diagnostic", action="store_true",
                        help="Keep occluded attempts in a separate diagnostic receipt")
    args = parser.parse_args()
    if args.rounds < 1 or not 30 <= args.count <= 2000:
        parser.error("Require positive rounds and 30 to 2000 wheel ticks")
    ui = read(args.paired)
    builds = dict(candidate=build_binding(args.candidate, False))
    if args.baseline:
        builds["baseline"] = binding(args.baseline)
    require(not ui["diagnostic"] and "large" in ui["cases"] and
            all(v == ui["builds"][k] for k, v in builds.items()), "Different benchmark package")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    data = dict(complete=False, diagnostic=args.diagnostic,
                builds=builds, rounds=args.rounds, wheel_ticks=args.count,
                platform=platform_info(), trials=[], started=datetime.now(timezone.utc).isoformat(),
                paired_sha256=digest(args.paired),
                scripts={p.name: digest(p) for p in Path(__file__).parent.glob("*.py")},
                scope="PID-filtered DXGI submit times during continuous private WM_MOUSEWHEEL "
                      "delivery. Per-stream samples: start_ms, call_ms, sync_interval. "
                      "No kernel, DWM or physical presentation measurement.")
    try:
        with temporary_data() as root:
            archive = fixture(root, "large")
            checksum = digest(archive)
            for rep in range(1, args.rounds+1):
                for role in (list(builds) if rep % 2 else list(reversed(builds))):
                    row = dict(rep=rep, build=role, archive_sha256=checksum,
                               compilers_at_start=competing_compilers())
                    data["trials"].append(row)
                    with private_app(getattr(args, role), [archive], root/f"{rep}-{role}", row) as app:
                        trial(ui, args.paired, app, row, out, args.count, args.diagnostic)
                    require(checksum == digest(archive), "Source archive changed")
                    print(role, rep, [(s["event"], s["result"], s["statistics"])
                                      for s in row["streams"]], flush=True)
        for role, image in builds.items():
            current = (build_binding(args.candidate, False)
                       if role == "candidate" else binding(args.baseline))
            require(current == image, "Package changed during DXGI observation")
        data["complete"] = True
    except Exception as error:
        data["error"] = repr(error)
        raise
    finally:
        (out / "presents.json").write_text(json.dumps(data, ensure_ascii=False, indent=2),
                                           encoding="utf-8")


if __name__ == "__main__":
    main()
