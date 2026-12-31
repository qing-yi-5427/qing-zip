"""Time NanaZip's technical listing independently of the UI and Rust parser.

Only the pinned, ordinary, 100,000-file ZIP and the matched local portable
runtime are accepted. Output never leaves the private temporary directory.
The pipe cases model output transport, not the production validation path.
"""
from __future__ import annotations

import argparse
import ctypes
from datetime import datetime, timezone
import hashlib
import itertools
import json
import math
import msvcrt
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
import tempfile
from threading import Thread
import time
import winreg

import pywintypes
import win32file
import win32pipe

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "native-bench"))
from benchmark import fixture
from classic_inputs import GUI, check_builds, destination, prepare_host
from classic_session import flag
from host import digest, environment, require
from metrics import competing_compilers


ENGINE = "runtime/nanazip/NanaZip.Universal.Console.exe"
COMMAND = ["l", "-stxZealFS", "-ba", "-y", "-sccUTF-8", "-spd", "-bsp2",
           "-slt", "-slmu", "--"]
MODES = ("file", "read", "poll")
CLOCK = time.perf_counter_ns


def unrestricted():
    # Leave managed machines alone even if the policy would allow this ZIP.
    try:
        key = winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"Software\Policies\M2Team\NanaZip",
                             access=winreg.KEY_READ | winreg.KEY_WOW64_64KEY)
    except FileNotFoundError:
        return
    key.Close()
    raise RuntimeError("A local NanaZip policy exists. Skip direct transport measurements.")


def now():
    return datetime.now(timezone.utc).isoformat()


def process_times(process):
    # The child handle is still alive after Popen.wait(). FILETIME is in 100 ns.
    fields = [ctypes.c_ulonglong() for _ in range(4)]
    require(ctypes.windll.kernel32.GetProcessTimes(
        ctypes.c_void_p(int(process._handle)), *(ctypes.byref(x) for x in fields)),
        "No child CPU information")
    return dict(kernel_ms=fields[2].value / 10000, user_ms=fields[3].value / 10000)


def drain(read, spool, poll, data):
    reads = empty = consumed = sleeps = 0
    first = None
    cpu = time.thread_time_ns()
    try:
        while True:
            try:
                size = 128 * 1024
                if poll:
                    _, count, _ = win32pipe.PeekNamedPipe(read, 0)
                    if not count:
                        empty += 1
                        start = CLOCK()
                        time.sleep(.001)
                        sleeps += CLOCK() - start
                        continue
                    size = min(size, count)
                _, block = win32file.ReadFile(read, size)
            except pywintypes.error as error:
                if error.winerror == 109:
                    break
                raise
            require(block, "Short pipe read")
            first = first or CLOCK()
            reads += 1
            consumed += len(block)
            require(consumed <= 128 * 1024 * 1024 and spool.write(block) == len(block),
                    "Unexpected pipe output")
        data.update(reads=reads, empty_polls=empty, sleep_ms=sleeps / 1e6,
                    read_bytes=consumed, first=first, reader_cpu_ms=(time.thread_time_ns() - cpu) / 1e6)
    except Exception as exc:
        data["reader_error"] = str(exc)
    finally:
        read.Close()


def trial(engine, source, root, env, mode):
    data = dict(mode=mode, started=now())
    require(not competing_compilers(), "Wait for other builds")
    unrestricted()
    with tempfile.TemporaryFile(dir=root, buffering=0) as spool, tempfile.TemporaryFile(dir=root) as err:
        pipe = mode != "file"
        if pipe:
            reader, writer = win32pipe.CreatePipe(None, 256 * 1024)
            writer = os.fdopen(msvcrt.open_osfhandle(writer.Detach(), os.O_WRONLY | os.O_BINARY),
                               "wb", buffering=0)
        start = CLOCK()
        try:
            child = subprocess.Popen([engine, *COMMAND, source], cwd=root, env=env,
                                     stdin=subprocess.DEVNULL, stdout=writer if pipe else spool,
                                     stderr=err, creationflags=8)  # DETACHED_PROCESS
        except Exception:
            if pipe:
                writer.close()
                reader.Close()
            raise
        with child:
            try:
                if pipe:
                    writer.close()
                    worker = Thread(target=drain, args=(reader, spool, mode == "poll", data),
                                    daemon=True)
                    worker.start()
                code = child.wait(timeout=30)
                data["child_ms"] = (CLOCK() - start) / 1e6
                if pipe:
                    worker.join(5)
                    require(not worker.is_alive() and not data.get("reader_error"),
                            "Incomplete read " + str(data.get("reader_error")))
                    data["first_ms"] = (data.pop("first") - start) / 1e6
                data["elapsed_ms"] = (CLOCK() - start) / 1e6
                require(code == 0, f"Engine failed with {code}")
                data.update(process_times(child))
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait()
        data["completed"] = now()
        spool.seek(0)
        content = spool.read(128 * 1024 * 1024 + 1)
        require(0 < len(content) <= 128 * 1024 * 1024, "Unexpected listing size")
        require(not pipe or len(content) == data["read_bytes"], "Lost bytes")
        data["bytes"] = len(content)
        data["sha256"] = hashlib.sha256(content).hexdigest()
        require(content.count(b"Path = ") == 100000 and
                "A001-交接清单.txt".encode() in content and
                "B099999-项目记录.txt".encode() in content, "Wrong directory listing")
        return data


def stats(xs):
    values = sorted(xs)

    def rank(p):
        return values[math.ceil(p * len(values)) - 1]

    return dict(n=len(xs), median=median(xs), p95=rank(.95), p99=rank(.99), maximum=values[-1])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run", required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--pin", required=True)
    args = parser.parse_args()
    out = destination(args.run)
    require(not out.exists(), "Use a fresh name")
    unrestricted()
    package = check_builds(args.candidate, args.pin)
    host = prepare_host()
    engine = args.candidate.resolve(strict=True).parent / ENGINE
    engine_hash = package["builds"]["gui"]["candidate"]["package"][ENGINE]
    require(digest(engine) == engine_hash, "Runtime mismatch")
    out.mkdir()
    rows = []
    record = dict(started=now(), host=host, build=args.pin, engine=engine_hash, command=COMMAND,
                  source_sha256=GUI["large"], driver=digest(Path(__file__)), trials=rows)
    with tempfile.TemporaryDirectory(prefix="qing-transport-") as area:
        root = Path(area).resolve(strict=True)
        require(root.parent == Path(host["temporary_root"]), "Unexpected work area")
        env = environment(root / "profile", False, {})
        source = fixture(root, "large")
        require(digest(source) == GUI["large"], "Wrong fixture")
        schedule = [MODES, *itertools.permutations(MODES), *itertools.permutations(MODES)]
        with (out / "trials.jsonl").open("x", encoding="utf8") as stream:
            for rep, order in enumerate(schedule):
                for i, mode in enumerate(order):
                    require(flag() == host["session_flag"], "Session changed")
                    row = trial(engine, source, root, env, mode)
                    row.update(rep=rep, order=i)
                    rows.append(row)
                    print(json.dumps(row), file=stream, flush=True)
                    require(row["sha256"] == rows[0]["sha256"], "Listings differ")
        require(digest(source) == GUI["large"] and digest(engine) == engine_hash,
                "Input or engine changed")
    require(package == check_builds(args.candidate, args.pin), "Builds changed")
    summary = {}
    for mode in MODES:
        trials = [r for r in rows if r["rep"] and r["mode"] == mode]
        fields = [k for k in trials[0] if k.endswith("_ms") or k in ("reads", "empty_polls")]
        summary[mode] = {k: stats([r[k] for r in trials]) for k in fields}
        print(mode, "end-to-end ms", summary[mode]["elapsed_ms"])
    record.update(completed=now(), summary=summary, raw=digest(out / "trials.jsonl"))
    with (out / "summary.json").open("x", encoding="utf8") as stream:
        json.dump(record, stream, ensure_ascii=False, indent=2, allow_nan=False)
    print("summary", digest(out / "summary.json"))


if __name__ == "__main__":
    main()
