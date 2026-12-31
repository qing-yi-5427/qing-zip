"""Check the public ZIP test command. Optionally compare two packages on 192 MiB.

Run with --cli PACKAGE/qzip.exe --require-parallel for the ordinary regression
matrix. Add --base OLD_PACKAGE/obz.exe --receipt result.json for alternating
measurements of the same archive and the GUI's default create plus test sequence.
"""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import random
import re
import shutil
import statistics
import struct
import subprocess
import tempfile
import time
import warnings
import zipfile


MIB = 1024 * 1024
LANES = re.compile(r"^OA_ZIP_VERIFY lanes=(\d+)\b", re.MULTILINE)
CRC_FAILURE = re.compile(r"\bCRC\s+(?:verification\s+failed|failed|error|mismatch)\b", re.IGNORECASE)


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def binary_hashes(cli):
    files = [cli, cli.with_name(f"{cli.stem}-worker.exe"), cli.with_name("qing_zip_app.dll")]
    return {p.name: sha(p) for p in files if p.is_file()}


def make_source(root, blocks):
    source = root / "sample"
    source.mkdir()
    rng = random.Random(982715)
    lines = [
        (f"2026-12-09T12:24:{i % 60:02d} INFO event_id={i:03d} "
         f"component=archiver status=complete path=example/file-{i % 13}.bin\n").encode()
        for i in range(64)
    ]
    text = [(b"".join(lines[i:] + lines[:i]) * 4)[:16384] for i in range(64)]
    expected = {}
    for i in range(16):
        file = source / f"member-{i:02d}.bin"
        with file.open("wb") as out:
            for j in range(blocks):
                part = rng.randbytes(8192)
                out.write(text[(i + j) % 64] + part + part + rng.randbytes(32768))
        os.utime(file, (1704067200, 1704067200))
        expected[file.relative_to(root).as_posix()] = sha(file)
    os.utime(source, (1704067200, 1704067200))
    return source, expected


def check_members(archive, expected):
    with zipfile.ZipFile(archive) as reader:
        observed = {}
        for info in reader.infolist():
            if not info.is_dir():
                if info.filename in observed:
                    raise AssertionError(f"Unexpected duplicate {info.filename}")
                with reader.open(info) as stream:
                    observed[info.filename] = hashlib.file_digest(stream, "sha256").hexdigest()
        if observed != expected:
            raise AssertionError("Created ZIP differs from the source file names or contents")


def make_crc_error(original, target):
    # Change only the recorded CRC of a late regular member in both ZIP headers.
    shutil.copyfile(original, target)
    with zipfile.ZipFile(target) as archive:
        entries = archive.infolist()
        member = next(info for info in reversed(entries) if not info.is_dir())
        pos = archive.start_dir
    with target.open("r+b") as raw:
        for info in entries:
            raw.seek(pos)
            head = raw.read(46)
            if head[:4] != b"PK\x01\x02":
                raise AssertionError("Invalid fixture central directory")
            if info is member:
                bad = struct.pack("<I", info.CRC ^ 1)
                raw.seek(pos + 16)
                raw.write(bad)
                raw.seek(info.header_offset)
                local = raw.read(30)
                if local[:4] != b"PK\x03\x04" or info.flag_bits & 8:
                    raise AssertionError("Expected a ZIP with a local CRC")
                raw.seek(info.header_offset + 14)
                raw.write(bad)
                break
            pos += 46 + sum(struct.unpack_from("<HHH", head, 28))
    with zipfile.ZipFile(target) as archive:
        if archive.testzip() != member.filename:
            raise AssertionError("Reference reader did not detect the changed CRC")
    return member.filename


def launch(cli, args, env, cwd, valid=True, expected_entries=None):
    started = time.perf_counter_ns()
    result = subprocess.run([str(cli), *map(str, args)], cwd=cwd, env=env,
                            stdin=subprocess.DEVNULL, capture_output=True, timeout=120)
    seconds = (time.perf_counter_ns() - started) / 1e9
    log = result.stderr.decode("utf-8", errors="replace")
    if valid != (result.returncode == 0):
        raise AssertionError(f"{cli} {args} exit {result.returncode}: {log[-1200:]}")
    if valid:
        response = json.loads(result.stdout)
        if args[0] == "test" and response != {"valid": True}:
            raise AssertionError(f"Unexpected test response {response!r}")
        if expected_entries is not None:
            entries = [(entry["name"], entry["size"]) for entry in response["entries"]]
            if entries != expected_entries:
                raise AssertionError(f"Unexpected outer archive listing {entries!r}")
    return seconds, log


def positive_fixtures(root, source):
    for name, method, members in [
        ("empty.zip", zipfile.ZIP_STORED, []),
        ("small.zip", zipfile.ZIP_DEFLATED, [("folder/", b""), ("folder/empty", b""), ("text", b"abc")]),
        ("single.zip", zipfile.ZIP_DEFLATED, [("single", next(source.glob("*.bin")).read_bytes())]),
    ]:
        path = root / name
        with zipfile.ZipFile(path, "w", method) as writer:
            for member, data in members:
                writer.writestr(member, data)
        yield path
    path = root / "medium.zip"
    rng = random.Random(1297)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_STORED) as writer:
        for i in range(64):
            writer.writestr(f"part-{i:02d}.dat", rng.randbytes(64 * 1024))
    yield path
    # Both ordinary ZIPs exceed the parallel size and member thresholds.
    for name in ("bzip2.zip", "duplicate.zip"):
        path = root / name
        expected = []
        with warnings.catch_warnings(), zipfile.ZipFile(path, "w") as writer:
            warnings.filterwarnings("ignore", message="Duplicate name:.*", category=UserWarning)
            for member in sorted(source.iterdir()):
                with member.open("rb") as stream:
                    data = stream.read(MIB)
                    writer.writestr(member.name, data)
                    expected.append((member.name, hashlib.sha256(data).digest()))
            if name == "bzip2.zip":
                final_name, data, method = "legacy.txt", b"line\n" * 300, zipfile.ZIP_BZIP2
            else:
                final_name, data, method = "member-00.bin", b"newer version", zipfile.ZIP_STORED
            writer.writestr(final_name, data, method)
            expected.append((final_name, hashlib.sha256(data).digest()))
        with zipfile.ZipFile(path) as reader:
            observed = []
            for info in reader.infolist():
                with reader.open(info) as stream:
                    observed.append((info.filename, hashlib.file_digest(stream, "sha256").digest()))
            if observed != expected:
                raise AssertionError(f"Reference reader did not reproduce all members of {name}")
        yield path
    path = root / "text.gz"
    with gzip.open(path, "wb") as writer:
        writer.write(b"ordinary gzip note\n")
    yield path


def regression(cli, base, archive, source, root, env, require_parallel):
    profiled = dict(env, OPEN_ARCHIVE_PROFILE="1")
    records = {}
    work = root / "test-working-directory"
    work.mkdir()

    def check(label, path, opts=(), *, bad_member=None, eligible=False, compare_base=True):
        before = sha(path)
        valid = bad_member is None
        _, log = launch(cli, ["test", path, *opts], profiled, work, valid=valid)
        lanes = [int(value) for value in LANES.findall(log)]
        if require_parallel and eligible and not lanes:
            raise AssertionError(f"Expected parallel validation for {label}: {log[-1200:]}")
        if (lanes and not eligible) or any(not 2 <= n <= 16 for n in lanes):
            raise AssertionError(f"Unexpected parallel lanes {lanes} for {label}")
        def crc_diagnostic(log):
            if valid:
                return None
            for line in log.replace("\\", "/").splitlines():
                if CRC_FAILURE.search(line) and bad_member in line:
                    return line.strip()
            raise AssertionError(f"Expected CRC failure naming {bad_member} for {label}: {log[-1200:]}")

        crc = crc_diagnostic(log)
        if base and compare_base:
            _, base_log = launch(base, ["test", path, *opts], profiled, work, valid=valid)
            crc_diagnostic(base_log)
        if sha(path) != before:
            raise AssertionError(f"Verifier changed {label}")
        if any(work.iterdir()):
            raise AssertionError(f"Verifier produced files in the working directory for {label}")
        records[label] = {"accepted": valid, "sha256": before, "parallel_lanes": lanes}
        if crc:
            records[label]["diagnostic"] = crc

    check("deflate", archive, eligible=True)
    check("explicit-threads", archive, ("--threads", "2"))
    for path in positive_fixtures(root, source):
        check(path.name, path)
    # Older releases misclassified an ordinary stored archive of this license
    # fixture as the ACE file it contains. Check this newly fixed case separately.
    ace = Path(__file__).resolve().parents[1] / "qzip-rs/tests/fixtures/legacy/license1.ace"
    check("standalone-ace", ace)
    wrapped = root / "license-archive.zip"
    with zipfile.ZipFile(wrapped, "w", zipfile.ZIP_STORED) as writer:
        writer.write(ace, ace.name)
    check_members(wrapped, {ace.name: sha(ace)})
    check("stored-ace-member", wrapped, compare_base=False)
    launch(cli, ["list", wrapped], profiled, work, expected_entries=[(ace.name, ace.stat().st_size)])
    broken_wrapped = root / "bad-license-archive.zip"
    check("stored-ace-member-bad-crc", broken_wrapped, bad_member=make_crc_error(wrapped, broken_wrapped),
          compare_base=False)
    # An interrupted download can contain its complete member yet end partway
    # through the ZIP directory. The error must describe that outer archive.
    partial = root / "partial-download.zip"
    shutil.copyfile(wrapped, partial)
    with zipfile.ZipFile(wrapped) as reader, partial.open("r+b") as stream:
        stream.truncate(reader.start_dir + 8)
    before = sha(partial)
    _, diagnostic = launch(cli, ["test", partial], profiled, work, valid=False)
    if "unexpected end of archive" not in diagnostic.lower() or sha(partial) != before:
        raise AssertionError(f"Missing outer ZIP truncation diagnosis: {diagnostic[-1200:]}")
    records["partial-zip-with-ace"] = {"accepted": False, "sha256": before, "outer_zip_truncation": True}
    stored = root / "stored.zip"
    with zipfile.ZipFile(stored, "w", zipfile.ZIP_STORED) as writer:
        for path in sorted(source.iterdir()):
            writer.write(path, path.name)
    check("stored", stored, eligible=True)
    broken = root / "wrong-crc.zip"
    bad_member = make_crc_error(archive, broken)
    check("wrong-crc", broken, bad_member=bad_member, eligible=True)
    check("wrong-crc-explicit-threads", broken, ("--threads", "2"), bad_member=bad_member)
    records["wrong-crc"]["member"] = bad_member
    return records


def stats(values):
    return {"min": min(values), "median": statistics.median(values), "max": max(values)}


def benchmark(builds, archive, source, expected, root, env, rounds):
    saved = sha(archive)
    rows = []
    order = list(builds)
    for i in range(rounds + 1):
        for label in order if i % 2 else reversed(order):
            cli = builds[label]
            test, _ = launch(cli, ["test", archive], env, root)
            created = root / "created.zip"
            create, _ = launch(cli, ["create", created, source, "--format", "zip", "--level", "5"], env, root)
            verify, _ = launch(cli, ["test", created], env, root)
            check_members(created, expected)
            row = {"build": label, "round": i, "verify_s": test, "create_s": create,
                   "post_create_verify_s": verify, "create_and_verify_s": create + verify,
                   "created_bytes": created.stat().st_size, "created_sha256": sha(created)}
            created.unlink()
            for name in ("single", "small", "medium", "stored"):
                row[name + "_verify_s"], _ = launch(cli, ["test", root / (name + ".zip")], env, root)
            rows.append(row)
    if saved != sha(archive):
        raise AssertionError("Shared measurement archive was modified")
    medians = {label: {field: stats([r[field] for r in rows if r["round"] and r["build"] == label])
                       for field in ("verify_s", "create_s", "create_and_verify_s",
                                     "single_verify_s", "small_verify_s", "medium_verify_s", "stored_verify_s")}
               for label in builds}
    return {"round_zero_is_warmup": True, "rows": rows, "summary": medians}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--base", type=Path)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--receipt", type=Path)
    parser.add_argument("--rounds", type=int, choices=range(3, 16), default=7)
    parser.add_argument("--require-parallel", action="store_true")
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    base = args.base.resolve(strict=True) if args.base else None
    with tempfile.TemporaryDirectory(dir=args.temp_dir, prefix="verify-zip-") as tmp:
        root = Path(tmp).resolve()
        env = os.environ.copy()
        env.pop("OPEN_ARCHIVE_PROFILE", None)
        for key in ("LOCALAPPDATA", "APPDATA", "TMP", "TEMP"):
            (root / key).mkdir()
            env[key] = str(root / key)
        source, expected = make_source(root, 192 if base else 32)
        archive = root / "same.zip"
        launch(base or cli, ["create", archive, source, "--format", "zip", "--level", "5"], env, root)
        check_members(archive, expected)
        report = {"platform": platform.platform(), "logical_cpus": os.cpu_count(),
                  "candidate_binaries_sha256": binary_hashes(cli),
                  "source_sha256": expected, "archive_sha256": sha(archive),
                  "archive_bytes": archive.stat().st_size, "payload_bytes": sum(p.stat().st_size for p in source.iterdir()),
                  "cases": regression(cli, base, archive, source, root, env, args.require_parallel)}
        if base:
            report["base_binaries_sha256"] = binary_hashes(base)
            report["timing"] = benchmark({"base": base, "candidate": cli}, archive, source, expected, root, env, args.rounds)
        if {p.relative_to(root).as_posix(): sha(p) for p in source.iterdir()} != expected:
            raise AssertionError("Source files changed during acceptance")
    if args.receipt:
        args.receipt.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report.get("timing", {}).get("summary", report["cases"]), indent=2))


if __name__ == "__main__":
    main()
