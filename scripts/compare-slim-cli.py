"""Compare two x64 portable obz.exe builds on generated ordinary files (Python 3.11+).

Only behavior is a pass/fail gate. Timings include process launch, pipes and exit.
One warm-up pair per case is excluded. No attempt is made to flush OS caches.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import random
import statistics
import struct
import subprocess
import tempfile
import time
import zipfile


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def identify(exe):
    with exe.open("rb") as stream:
        stream.seek(60)
        stream.seek(struct.unpack("<I", stream.read(4))[0])
        require(stream.read(6) == b"PE\0\0\x64\x86", f"Expected x64 PE image: {exe}")
        stream.seek(24 + 68 - 6, 1)
        require(stream.read(2) == b"\x03\0", f"Expected console subsystem: {exe}")
    images = {p.name: {"bytes": p.stat().st_size, "sha256": sha(p)}
              for p in sorted(exe.parent.iterdir()) if p.suffix.lower() in (".exe", ".dll")}
    return {"exe": str(exe), "images": images}


def isolated_env(work):
    env = {k: v for k, v in os.environ.items()
           if not k.upper().startswith(("OPEN_ARCHIVE_", "QING_TEST_", "QING_ZIP_", "OA_"))}
    for key, name in (("APPDATA", "roaming"), ("LOCALAPPDATA", "local"),
                      ("USERPROFILE", "user"), ("TMP", "tmp")):
        path = work / name
        path.mkdir()
        env[key] = str(path)
    env["TEMP"] = env["TMP"]
    return env


def invoke(exe, work, env, args, *, data=None, code=0, log=None):
    command = [exe, *args]
    start = time.perf_counter_ns()
    child = subprocess.run(command, cwd=work, env=env, input=data, capture_output=True,
                           stdin=subprocess.DEVNULL if data is None else None,
                           timeout=120, creationflags=subprocess.CREATE_NO_WINDOW)
    elapsed = (time.perf_counter_ns() - start) / 1e6
    out = child.stdout.decode("utf-8")
    err = child.stderr.decode("utf-8")
    if log is not None:
        log.update(exit=child.returncode, stdout=out, stderr=err, elapsed_ms=elapsed)
    label = f"{exe} {args[0]}"
    require(child.returncode == code, f"{label} exited {child.returncode}: {err[:600]}")
    if code:
        require(not out and err.startswith("error: "), f"{label} wrong error streams")
        return err, elapsed
    require(not err and out.endswith("\n"), f"{label} invalid output streams: {err[:600]}")
    if args[0] == "--help":
        require("USAGE:" in out and "--password-stdin" in out, f"{label} incomplete help")
        return out, elapsed
    return json.loads(out), elapsed


def manifest(folder):
    return {p.relative_to(folder).as_posix(): sha(p) if p.is_file() else None
            for p in folder.rglob("*")}


def check_zip(path, expected):
    with zipfile.ZipFile(path) as archive:
        rows = archive.infolist()
        require(len(rows) == len(expected), "Wrong ZIP entry count")
        for row in rows:
            with archive.open(row) as stream:
                digest = hashlib.file_digest(stream, "sha256").hexdigest()
            require(expected.get(row.filename) == digest, f"Bad ZIP member: {row.filename}")


def behavior(exe, work, env, small, other, log):
    def check(key, *args, **options):
        log[key] = {}
        return invoke(exe, work, env, args, log=log[key], **options)[0]

    check("help", "--help")
    require("unknown command" in check("unknown", "no-such-command", code=1), "Wrong CLI error")
    require("invalid request" in check("invalid_json", "json", data=b"{", code=1), "Wrong JSON error")
    expected = {"path": str(small), "size": small.stat().st_size, "hashes": {"SHA256": sha(small)}}
    require(check("checksum", "checksum", small, "--hash", "SHA256") == expected, "Wrong checksum")
    request = {"operation": "checksum", "path": str(small), "hashes": ["SHA256"]}
    data = json.dumps(request, ensure_ascii=False).encode("utf-8")
    require(check("json_stdin", "json", data=data) == expected, "Wrong stdin JSON checksum")

    plain = work / "压缩 测试.zip"
    require(check("create", "create", plain, small, other, "--format", "zip") ==
            {"outputs": [str(plain)]}, "Wrong create result")
    check_zip(plain, {f.name: sha(f) for f in (small, other)})
    before = sha(plain)
    rows = check("list", "list", plain)["entries"]
    require(len(rows) == 2 and {r["name"]: r["size"] for r in rows} ==
            {f.name: f.stat().st_size for f in (small, other)}, "Wrong ZIP listing")
    require(check("test", "test", plain) == {"valid": True}, "ZIP integrity test failed")
    selected = work / "selected"
    result = check("selected", "extract", plain, selected, "--include", small.name)
    require(result == {"files": 1, "destination": str(selected)} and
            manifest(selected) == {small.name: sha(small)} and sha(plain) == before,
            "Selective ZIP extraction changed the wrong files")

    encrypted = work / "encrypted.zip"
    password = "Qz 测试 123!\r\n".encode()
    check("create_aes", "create", encrypted, small, "--format", "zip", "--password-stdin",
          data=password)
    before = sha(encrypted)
    rows = check("list_aes", "list", encrypted)["entries"]
    require(len(rows) == 1 and rows[0]["encrypted"] and "AES-256" in rows[0]["method"],
            "Expected AES-256")
    wrong = work / "wrong"
    check("wrong_password", "extract", encrypted, wrong, "--password-stdin", data=b"wrong\n", code=1)
    require(not manifest(wrong), "Incorrect password published output")
    decrypted = work / "decrypted"
    check("decrypt", "extract", encrypted, decrypted, "--password-stdin", data=password)
    require(manifest(decrypted) == {small.name: sha(small)} and sha(encrypted) == before,
            "AES round trip failed")

    # Exercise multi-volume selection, including the CLI's internal worker dispatch.
    split = work / "split.7z"
    check("create_split", "create", split, small, other, "--format", "7z", "--volume", "65536")
    parts = {p: sha(p) for p in work.glob("split.7z.*")}
    require(len(parts) > 1, "Expected multiple 7z volumes")
    out = work / "split-out"
    check("select_split", "extract", work / "split.7z.001", out, "--include", other.name)
    require(manifest(out) == {other.name: sha(other)} and all(sha(p) == h for p, h in parts.items()),
            "Split 7z selection or volume preservation failed")


def paired(case, args_for, validate, clients, rounds):
    pairs = []
    for index in range(rounds + 1):
        pair = {}
        for role in list(clients)[::1 if index % 2 == 0 else -1]:
            exe, work, env = clients[role]
            with tempfile.TemporaryDirectory(dir=work) as tmp:
                args = args_for(Path(tmp))
                result, elapsed = invoke(exe, work, env, args)
                validate(args, result)
                pair[role] = elapsed
        pairs.append(pair)
    warmup = pairs.pop(0)
    medians = {role: statistics.median(pair[role] for pair in pairs) for role in clients}
    delta = [pair["candidate"] - pair["base"] for pair in pairs]
    print(f"{case}  {medians['base']:.3f} -> {medians['candidate']:.3f} ms", flush=True)
    return {"warmup_ms": warmup, "pairs_ms": pairs, "medians_ms": medians,
            "median_paired_delta_ms": statistics.median(delta),
            "candidate_over_base": medians["candidate"] / medians["base"]}


def compare(args, root, report):
    clients = {}
    for role in ("base", "candidate"):
        exe = getattr(args, role).resolve(strict=True)
        report["builds"][role] = identify(exe)
        work = root / role
        work.mkdir()
        clients[role] = exe, work, isolated_env(work)

    source = root / "source"
    source.mkdir()
    small, other, large = source / "空 格.txt", source / "second.bin", source / "mixed.bin"
    small.write_bytes("样本 · qing-zip\n".encode() * 256)
    rng = random.Random(7429)
    other.write_bytes(rng.randbytes(256 * 1024))
    with large.open("xb") as stream:
        for n in range(128):
            stream.write(f"row-{n:03d}\n".encode() * 12288)
            stream.write(rng.randbytes(32768))
    paths = (small, other, large)
    archive = source / "reference.zip"
    with zipfile.ZipFile(archive, "x") as z:
        for file in paths:
            z.writestr(zipfile.ZipInfo(file.name), file.read_bytes(),
                       compress_type=zipfile.ZIP_DEFLATED, compresslevel=6)
    digests = manifest(source)
    report["corpus"] = {f.name: {"bytes": f.stat().st_size, "sha256": digests[f.name]}
                        for f in source.iterdir()}
    checks = report["behavior"]
    for role, (exe, work, env) in clients.items():
        checks[role] = {}
        behavior(exe, work, env, small, other, checks[role])
        require(manifest(source) == digests, f"{role} changed source files")
    def normalized(role, name):
        # The two output directories necessarily differ. Compare all other bytes.
        work = str(clients[role][1])
        escaped = json.dumps(work, ensure_ascii=False)[1:-1]
        row = checks[role][name]
        return [row["exit"], *(row[k].replace(escaped, "<work>").replace(work, "<work>")
                               for k in ("stdout", "stderr"))]

    for name in checks["base"]:
        require(normalized("base", name) == normalized("candidate", name),
                f"Output mismatch for {name}")
    report["matching_behavior"] = True

    def measure(case, command, validate):
        report["timings"][case] = paired(case, command, validate, clients, args.rounds)
        require(manifest(source) == digests, f"Source changed after {case}")

    measure("help", lambda _: ["--help"], lambda a, r: None)
    for case, file in (("checksum_small", small), ("checksum_large", large)):
        measure(case, lambda _: ["checksum", file, "--hash", "SHA256"],
                lambda a, r: require(r["hashes"]["SHA256"] == digests[file.name], "Bad SHA256"))
    measure("create_zip", lambda tmp: ["create", tmp / "new.zip", large, "--format", "zip"],
            lambda a, r: check_zip(a[1], {large.name: digests[large.name]}))
    measure("list_zip", lambda _: ["list", archive],
            lambda a, r: require(sorted(e["name"] for e in r["entries"]) ==
                                 sorted(f.name for f in paths), "Wrong listing"))
    measure("test_zip", lambda _: ["test", archive],
            lambda a, r: require(r == {"valid": True}, "ZIP test failed"))
    for case, options, files in (("extract_selected", ["--include", large.name], (large,)),
                                 ("extract_all", [], paths)):
        expected = {f.name: digests[f.name] for f in files}
        measure(case, lambda tmp: ["extract", archive, tmp / "out", *options],
                lambda a, r: require(r["files"] == len(files) and manifest(a[2]) == expected,
                                     "Wrong extracted file tree"))
    # A same-command size contrast helps separate launch cost from hashing work.
    # These wall-clock differences also include I/O. Negative deltas remain visible.
    timings = report["timings"]
    report["checksum_large_minus_small_median_ms"] = {
        role: timings["checksum_large"]["medians_ms"][role]
        - timings["checksum_small"]["medians_ms"][role] for role in clients
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("base", "candidate", "receipt"):
        parser.add_argument("--" + option, type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=7)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    report = {"passed": False, "matching_behavior": False, "rounds": args.rounds,
              "platform": platform.platform(), "python": platform.python_version(),
              "script_sha256": sha(Path(__file__)), "builds": {}, "behavior": {}, "timings": {},
              "measurement": "Wall time including startup, pipes and exit. Warm-up then alternating "
                             "candidate/base and base/candidate. No cache flush. Validation excluded."}
    args.receipt.parent.mkdir(parents=True, exist_ok=True)
    with args.receipt.open("x", encoding="utf-8") as output:
        try:
            with tempfile.TemporaryDirectory(prefix="qz-compare-") as tmp:
                compare(args, Path(tmp).resolve(), report)
            report["passed"] = True
        except Exception as error:
            report["error"] = str(error)
            raise
        finally:
            json.dump(report, output, indent=2, ensure_ascii=False)
            output.write("\n")


if __name__ == "__main__":
    main()
