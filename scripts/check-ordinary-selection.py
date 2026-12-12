"""Verify selected extraction and capped small-file writes on ordinary Windows files."""

import argparse
import hashlib
import json
import os
import shutil
import statistics
import subprocess
import tempfile
import time
import zipfile
from pathlib import Path

NOTE = "sample/000-note.txt"
DATA = b"12345678\n" * 125
OLD = b"keep this old note"
MIB = 1024 * 1024


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run(cli, source, dest, args, *, profile=False, error=False):
    env = os.environ.copy()
    env.pop("OPEN_ARCHIVE_PROFILE", None)
    if profile:
        env["OPEN_ARCHIVE_PROFILE"] = "1"
    command = [cli, "extract", source, dest, *args]
    t = time.perf_counter()
    proc = subprocess.run(
        command, env=env, capture_output=True, check=False, timeout=120
    )
    elapsed = round((time.perf_counter() - t) * 1000, 2)
    log = proc.stderr.decode("utf8", "replace")
    if error != bool(proc.returncode):
        raise AssertionError((command, proc.returncode, log[-700:], proc.stdout[-400:]))
    return elapsed, log


def verify_collision(cli, seven, folder, kind, mib):
    directory = folder / f"{kind}-{mib}"
    sample = directory / "sample"
    sample.mkdir(parents=True)
    (directory / NOTE).write_bytes(DATA)
    for i in (1, 2):
        (sample / f"{i}.txt").write_bytes(bytes([65 + i]) * ((mib // 2) * MIB))
    source = directory / ("input.zip" if kind == "zip" else "input.7z")
    method = (
        ["-tzip"]
        if kind == "zip"
        else ["-t7z", "-ms=on" if kind == "solid" else "-ms=off"]
    )
    subprocess.run(
        [seven, "a", *method, "-mx=3", "-mmt=2", source, "sample"],
        check=True,
        cwd=directory,
        stdout=subprocess.DEVNULL,
        timeout=120,
    )
    original = sha(source)
    results = {}
    for policy in ("new", "error", "skip", "rename", "overwrite"):
        out = directory / policy
        old = out / NOTE
        args = ["--include", NOTE, "--threads", "2"]
        if policy != "new":
            old.parent.mkdir(parents=True)
            old.write_bytes(OLD)
            before = old.stat().st_mtime_ns
            args.extend(["--overwrite", policy])
        elapsed, log = run(
            cli, source, out, args, profile=True, error=policy == "error"
        )
        files = [p for p in out.rglob("*") if p.is_file()]
        assert len(files) == (2 if policy == "rename" else 1), (policy, files, log)
        if policy in ("new", "overwrite"):
            assert old.read_bytes() == DATA
        else:
            assert old.read_bytes() == OLD and old.stat().st_mtime_ns == before
        if policy == "rename":
            assert next(p for p in files if p != old).read_bytes() == DATA
        if policy in ("skip", "rename", "overwrite"):
            granted = 0 if policy == "skip" else 1
            assert (
                f"OA_SELECTED_STAGE files={granted} skipped={1 - granted} total=" in log
            ), log
        results[policy] = {
            "ms": elapsed,
            "outputs": {p.relative_to(out).as_posix(): sha(p) for p in files},
            "profile": [
                line
                for line in log.splitlines()
                if line.startswith("OA_SELECTED_STAGE")
            ],
        }
        assert sha(source) == original
    return results


def reject_corruption(cli, seven, folder):
    # Independent stored blocks keep the selected note readable even though
    # a different file is corrupt. Verification must still fail, including skip.
    directory = folder / "damaged"
    (directory / "sample").mkdir(parents=True)
    (directory / NOTE).write_bytes(DATA)
    bad = b"contents-of-unselected-block-" * 50
    (directory / "sample/other.txt").write_bytes(bad)
    source = directory / "stored.7z"
    subprocess.run(
        [seven, "a", "-t7z", "-mx=0", "-ms=off", source, "sample"],
        cwd=directory,
        stdout=subprocess.DEVNULL,
        check=True,
        timeout=30,
    )
    data = bytearray(source.read_bytes())
    data[data.index(bad) + 10] ^= 0x80
    source.write_bytes(data)
    for policy in ("skip", "rename", "overwrite"):
        out = directory / policy
        old = out / NOTE
        old.parent.mkdir(parents=True)
        old.write_bytes(OLD)
        before = old.stat().st_mtime_ns
        _, log = run(
            cli,
            source,
            out,
            ["--include", NOTE, "--overwrite", policy],
            profile=True,
            error=True,
        )
        assert [p for p in out.rglob("*") if p.is_file()] == [old]
        assert old.read_bytes() == OLD and old.stat().st_mtime_ns == before
        assert "direct-extract" in log, log
    return True


def check_batches(cli, folder, loops, mixed=False):
    source = folder / ("mixed.zip" if mixed else "many.zip")
    inventory = {NOTE: DATA}
    for i in range(768):
        payload = (f"{i:04d},data,1,2,3\n".encode() * 170)[: 2568 if i < 524 else 2567]
        inventory[f"sample/group-{i % 16:02}/{i:03}.csv"] = payload
    if mixed:
        inventory["sample/container.bin"] = bytes(range(256)) * 32768
    with zipfile.ZipFile(
        source, mode="w", compression=zipfile.ZIP_DEFLATED, compresslevel=5
    ) as z:
        for name, data in inventory.items():
            z.writestr(name, data)
    original = sha(source)
    result = {str(n): {"ms": []} for n in ("auto", 1, 2, 4)}
    options = list(result)
    for trial in range(loops + 1):
        for cap in options:
            out = folder / f"{source.stem}-{trial}-{cap}"
            args = [] if cap == "auto" else ["--threads", cap]
            elapsed, log = run(cli, source, out, args, profile=trial == 0)
            paths = [p for p in out.rglob("*") if p.is_file()]
            assert len(paths) == len(inventory)
            for path in paths:
                assert path.read_bytes() == inventory[path.relative_to(out).as_posix()]
            if trial == 0:
                stats = {
                    tag: log.count(tag)
                    for tag in (
                        "direct-batch",
                        "direct-open-output",
                        "direct-commit-output",
                    )
                }
                stats["writer"] = next(
                    (x for x in log.splitlines() if "OA_DIRECT_WRITERS" in x), ""
                )
                assert stats["direct-batch"] > 0 and stats["direct-open-output"] == int(
                    mixed
                ), (cap, log[-900:])
                assert "batch=true" in stats["writer"]
                if cap != "auto":
                    assert int(stats["writer"].split("limit=")[1].split()[0]) <= int(
                        cap
                    )
                    assert (
                        "parallel=false" in stats["writer"]
                        and "OA_DIRECT_LANES" not in log
                    )
                result[cap]["diagnostic"] = stats
            else:
                result[cap]["ms"].append(elapsed)
        options = options[1:] + options[:1]
    for entry in result.values():
        if entry["ms"]:
            entry["median_ms"] = statistics.median(entry["ms"])
            entry["max_ms"] = max(entry["ms"])
    assert sha(source) == original
    return {
        "bytes": sum(map(len, inventory.values())),
        "files": len(inventory),
        "caps": result,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", required=True, type=Path)
    parser.add_argument("--seven", default=shutil.which("7z"))
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--loops", type=int, default=0)
    args = parser.parse_args()
    if not args.seven or not Path(args.seven).is_file():
        parser.error("pass --seven with the path of 7z.exe")
    cli = args.cli.resolve()
    report = {"cli_sha256": sha(cli)}
    with tempfile.TemporaryDirectory(prefix="qz-projection-") as d:
        root = Path(d)
        for kind in ("solid", "independent", "zip"):
            for mib in (8, 64) if args.loops else (8,):
                name = f"{kind}-{mib}"
                report[name] = verify_collision(cli, args.seven, root, kind, mib)
                print(name, "OK", flush=True)
        report["corruption_rejected"] = reject_corruption(cli, args.seven, root)
        for mixed in (False, True):
            key = "mixed" if mixed else "small"
            report[key] = check_batches(cli, root, args.loops, mixed)
            print(key, report[key], flush=True)
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
