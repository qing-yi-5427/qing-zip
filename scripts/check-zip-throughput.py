"""Reproducible ZIP selection and batch sweeps using only generated ordinary files."""
import argparse
import hashlib
import json
import os
import random
import statistics
import struct
import subprocess
import tempfile
import time
import zipfile
from pathlib import Path

K = 1024
M = K * K


def sha(data):
    return hashlib.sha256(data).hexdigest()


def run(cli, archive, output, *args, profile=False, error=False):
    env = os.environ.copy()
    env.pop("OPEN_ARCHIVE_PROFILE", None)
    if profile:
        env["OPEN_ARCHIVE_PROFILE"] = "1"
    start = time.perf_counter()
    p = subprocess.run([cli, "extract", archive, output, *args], env=env, capture_output=True, timeout=120)
    ms = round((time.perf_counter() - start) * 1000, 2)
    log = p.stderr.decode("utf8", "replace")
    assert error == bool(p.returncode), (cli, archive, args, p.returncode, log[-1000:])
    return ms, log


def check_outputs(folder, expected):
    actual = {p.relative_to(folder).as_posix(): sha(p.read_bytes()) for p in folder.rglob("*") if p.is_file()}
    assert actual == expected, (list(actual)[:10], list(expected)[:10])


def fixture(archive, sizes, random_data=False, selection=False):
    rng = random.Random(20261213)
    contents = {}
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=5) as z:
        if selection:
            z.writestr("only.txt", b"Q" * K)
            contents["only.txt"] = sha(b"Q" * K)
        for i, size in enumerate(sizes):
            if selection:
                data = b"".join(rng.randbytes(16 * K) * 2 for _ in range(size // (32 * K)))
            else:
                seed = rng.randbytes(min(size, 113))
                data = rng.randbytes(size) if random_data else (seed * (1 + size // len(seed)))[:size]
            name = f"data/part-{i:04}.dat"
            z.writestr(name, data)
            if not selection:
                contents[name] = sha(data)
    return contents


def exercise(clis, root, name, sizes, rounds, selection=False, random_data=False, threads=None):
    archive = root / (name + ".zip")
    expected = fixture(archive, sizes, random_data, selection)
    original = sha(archive.read_bytes())
    args = ["--include", "only.txt"] if selection else []
    if threads:
        args.extend(["--threads", str(threads)])
    stats = {label: {"ms": []} for label in clis}
    for trial in range(rounds+1):
        for label, cli in list(clis.items())[::1 if trial % 2 == 0 else -1]:
            with tempfile.TemporaryDirectory(dir=root) as folder:
                ms, log = run(cli, archive, folder, *args, profile=trial == 0)
                check_outputs(Path(folder), expected)
            if trial == 0:
                stats[label]["diagnostic"] = [line for line in log.splitlines()
                    if line.startswith(("OA_DIRECT_LANES", "OA_DIRECT_WRITERS", "OA_SELECTED_STAGE", "OA_DIRECT_EXTRACT"))]
                stats[label]["frames"] = log.count("OA_PHASE direct-batch ")
                stats[label]["handles"] = log.count("OA_PHASE direct-open-output ")
                if label == "candidate" and selection:
                    assert "OA_SELECTED_STAGE" in log, log[-1000:]
                    if threads:
                        assert "OA_DIRECT_LANES" not in log
            else:
                stats[label]["ms"].append(ms)
    assert sha(archive.read_bytes()) == original
    for group in stats.values():
        median = statistics.median(group["ms"])
        group["median"] = round(median, 2)
        group["mad"] = round(statistics.median(abs(x - median) for x in group["ms"]), 2)
    print(name, {key: (v["median"], v["frames"]) for key, v in stats.items()}, flush=True)
    return stats


def damaged(cli, root):
    src = root / "other-bad.zip"
    fixture(src, [M] * 16, selection=True)
    with zipfile.ZipFile(src) as z:
        central = z.start_dir
        local = z.infolist()[-1].header_offset
    raw = bytearray(src.read_bytes())
    offset = raw.rfind(b"PK\x01\x02", central)
    assert struct.unpack_from("<I", raw, offset + 42)[0] == local
    raw[local + 14] ^= 1
    raw[offset + 16] ^= 1
    src.write_bytes(raw)
    with zipfile.ZipFile(src) as z:
        assert z.read("only.txt") == b"Q" * K
        assert z.testzip() is not None
    diagnostics = {}
    for mode in ("new", "existing", "overwrite", "rename", "skip", "limited"):
        dest = root / mode
        saved = {}
        args = ["--include", "only.txt"]
        if mode in ("existing", "overwrite", "rename", "skip"):
            dest.mkdir()
            leaf = "unrelated" if mode == "existing" else "only.txt"
            (dest / leaf).write_bytes(b"keep")
            saved[leaf] = sha(b"keep")
        if mode in ("overwrite", "rename", "skip"):
            args.extend(["--overwrite", mode])
        if mode == "limited":
            args.extend(["--threads", "4"])
        _, log = run(cli, src, dest, *args, profile=True, error=True)
        assert "CRC" in log, log[-800:]
        check_outputs(dest, saved)
        assert src.read_bytes() == raw and not list(root.glob(".qing-zip-stage-*"))
        diagnostics[mode] = [s for s in log.splitlines() if "CRC" in s or "OA_DIRECT_LANES" in s]
    return diagnostics


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", required=True, type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--receipt", required=True, type=Path)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--full", action="store_true")
    args = parser.parse_args()
    clis = {"baseline": args.baseline} if args.baseline else {}
    clis["candidate"] = args.cli
    data = {"sha256": {key: sha(value.read_bytes()) for key, value in clis.items()}, "tests": {}}
    with tempfile.TemporaryDirectory(prefix="qz-zip-bench-") as directory:
        root = Path(directory)
        for mib in ([1, 32, 128] if args.full else [32]):
            for cap in ([None, 4] if mib == 32 else [None]):
                name = f"select-{mib}-{cap or 'auto'}"
                data["tests"][name] = exercise(clis, root, name, [M]*mib, args.rounds, selection=True, threads=cap)
        data["corrupt"] = damaged(args.cli, root)
        samples = {"below": [64*K]*256, "above": [64*K+1]*256}
        if args.full:
            samples.update({"many": [2567]*769, "random": [64*K+1]*256,
                            "medium": [120*K]*128, "before128": [128*K]*128,
                            "after128": [128*K+1]*128, "quarter": [256*K]*128,
                            "mixed": [3*K, 120*K, 97*K, 4*K, 150*K]*65,
                            "small": [64*K+1]*32, "cap4": [64*K+1]*256})
        for name, sizes in samples.items():
            data["tests"][name] = exercise(clis, root, name, sizes, args.rounds, random_data=name == "random",
                                            threads=4 if name == "cap4" else None)
        args.receipt.write_text(json.dumps(data, indent=2, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    main()
