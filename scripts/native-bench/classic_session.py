"""Read only the lock flag on the current Windows session. No input or desktop access."""
from __future__ import annotations

import argparse
import ctypes as c
from datetime import datetime, timezone
from pathlib import Path
import re
import time


def flag():
    # WTSINFOEXW Level = 1, followed by an 8-byte aligned union on x64.
    # Inspect only Level and Data.WTSInfoExLevel1.SessionFlags. Do not copy
    # names, session identities, counters, or any account information.
    if c.sizeof(c.c_void_p) != 8:
        raise RuntimeError("Use an x64 Python driver")
    wts = c.WinDLL("wtsapi32", use_last_error=True)
    query = wts.WTSQuerySessionInformationW
    query.argtypes = (c.c_void_p, c.c_uint32, c.c_int, c.POINTER(c.c_void_p), c.POINTER(c.c_uint32))
    query.restype = c.c_int
    free = wts.WTSFreeMemory
    free.argtypes = (c.c_void_p,)
    free.restype = None
    ptr, length = c.c_void_p(), c.c_uint32()
    if not query(None, 0xffffffff, 25, c.byref(ptr), c.byref(length)):
        raise c.WinError(c.get_last_error())
    try:
        if length.value < 20 or not ptr.value or c.c_uint32.from_address(ptr.value).value != 1:
            raise RuntimeError("Unexpected WTS session format")
        value = c.c_int32.from_address(ptr.value + 16).value
        if value not in (0, 1):
            raise RuntimeError("Unknown session lock flag")
        return value
    finally:
        free(ptr)


def observe(folder, seconds):
    deadline = time.monotonic() + seconds
    with (folder / "session-observations.txt").open("x", encoding="ascii") as out:
        print("utc action flag", file=out, flush=True)
        previous = None
        while True:
            value = flag()
            done = (folder / "concluded.txt").exists() or time.monotonic() >= deadline
            action = "begin" if previous is None else ("end" if done else "poll")
            stamp = datetime.now(timezone.utc).isoformat()
            print(stamp, action, value, file=out, flush=True)
            if previous != value or done:
                print(stamp, action, value, flush=True)
            if done:
                break
            previous = value
            time.sleep(1)


def samples(path):
    header, *lines = path.read_text(encoding="ascii").splitlines()
    if header != "utc action flag" or len(lines) < 2:
        raise ValueError("Missing session observations")
    result = []
    for i, line in enumerate(lines):
        stamp, action, value = line.split()
        expected = "begin" if i == 0 else ("end" if i == len(lines) - 1 else "poll")
        t = datetime.fromisoformat(stamp)
        if (action != expected or value not in ("0", "1") or t.tzinfo is None or
                (result and result[-1][0] >= t)):
            raise ValueError("Invalid or incomplete session observations")
        result.append((t, int(value)))
    return result


def session_span(data, start, end):
    """Include both bracketing samples. Uncertain transitions remain mixed."""
    before = [i for i, (t, _) in enumerate(data) if t <= start]
    after = [i for i, (t, _) in enumerate(data) if t >= end]
    selection = data[before[-1] if before else 0:after[0]+1 if after else len(data)]
    gap = max(((b[0]-a[0]).total_seconds() for a, b in zip(selection, selection[1:])), default=0)
    return dict(covered=bool(before and after and start < end), samples=len(selection),
                flags=sorted({v for _, v in selection}), max_gap_seconds=gap)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run", required=True)
    parser.add_argument("--seconds", type=int, default=1500)
    args = parser.parse_args()
    if not re.fullmatch("[A-Za-z0-9_-]+", args.run) or not 1 <= args.seconds <= 14400:
        parser.error("Expected a run name and a bounded observation duration")
    folder = Path(__file__).resolve().parents[2] / "evidence" / "baseline" / args.run
    if not (folder / "plan.json").is_file() or (folder / "concluded.txt").exists():
        parser.error("Use a fresh preflight folder")
    observe(folder, args.seconds)


if __name__ == "__main__":
    main()
