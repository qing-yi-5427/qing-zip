"""Measure package CLI compression, integrity test and extraction on ordinary files.

All builds receive the same source tree and the same archive bytes for reads.
Verify file digests outside timing. Reuse existing Windows CLI job accounting.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import zipfile

from benchmark import binding, measurement_sources
from host import SCRIPTS, digest, environment, require, temporary_data
from metrics import cli_metrics, distribution, kernel, platform_info
from native_images import AB25, GUI, LEGACY_IMAGES, release_cli
from stage_release import verify_release


PAIR = SCRIPTS / "benchmark-extract-pairs.py"
reference = runpy.run_path(str(PAIR))["reference"]


def cli_binding(cli, role):
    """Validate a complete package before running the supplied CLI path."""
    if role == "baseline" and cli.parent.name == "release":
        require(cli.name == LEGACY_IMAGES.cli, "Expected the 0.18 CLI")
        reference = verify_release(cli.parent.parent)
        require(reference["files"][LEGACY_IMAGES.cli] == digest(cli), "Unexpected reference CLI")
    else:
        frozen = digest(cli.parent.parent / "build.json") == AB25
        require(cli == release_cli(cli.with_name(GUI), frozen=frozen),
                "Unexpected CLI for the reviewed native package")
    return binding(cli, gui=False)


def check_tree(root, expected):
    actual = {p.relative_to(root).as_posix(): [p.stat().st_size, digest(p)]
              for p in root.rglob("*") if p.is_file()}
    require(actual == expected, "Extracted file set or contents differ from the input")
    needed = {d.as_posix() for name in expected for d in Path(name).parents if d != Path(".")}
    folders = {p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_dir()}
    require(needed == folders, "Extracted directory set differs from the input")


def check_zip(archive, expected):
    with zipfile.ZipFile(archive) as z:
        entries = [m for m in z.infolist() if not m.is_dir()]
        require(len(entries) == len(expected), "Unexpected ZIP member count")
        actual = {m.filename: [m.file_size, hashlib.sha256(z.read(m)).hexdigest()] for m in entries}
        require(actual == expected, "Independent ZIP verification failed")


def plain(cli, args, work, env):
    result = subprocess.run([cli, *args], cwd=work, env=env, timeout=180,
                            stdin=subprocess.DEVNULL, capture_output=True,
                            creationflags=subprocess.CREATE_NO_WINDOW)
    require(result.returncode == 0, f"{args[0]} failed: {result.stderr.decode(errors='replace')[:500]}")


def invoke(cli, args, work, env, byte_count):
    started = datetime.now(timezone.utc).isoformat()
    _, _, row = cli_metrics["run"](kernel, cli, args, work, env, interval_ms=25, use_job=True)
    row.update(started_utc=started, ended_utc=datetime.now(timezone.utc).isoformat())
    row["mib_per_second"] = byte_count / (1024**2 * row["elapsed_ms"] / 1000)
    return row


def create(archive, source):
    return ["create", archive, source, "--format", archive.suffix[1:], "--level", "5"]


def trial(work, cli, env, row, source, archive, expected):
    byte_count = sum(item[0] for item in expected.values())
    created = work / archive.name
    write = invoke(cli, create(created, source), work, env, byte_count)
    row.update(create=write, produced_sha256=digest(created), size=created.stat().st_size)
    # Validate separately written archives outside throughput timing.
    if archive.suffix == ".zip":
        check_zip(created, expected)
    else:
        target = work / "roundtrip"
        plain(cli, ["extract", created, target], work, env)
        check_tree(target, expected)
    require(digest(created) == row["produced_sha256"], "Validating the archive changed it")
    check_tree(source.parent, expected)
    # Use identical immutable input for both readers, even if compression differs.
    require(digest(archive) == row["archive_sha256"], "Archive changed before read")
    row["test"] = invoke(cli, ["test", archive], work, env, byte_count)
    target = work / "extracted"
    row["extract"] = invoke(cli, ["extract", archive, target], work, env, byte_count)
    check_tree(target, expected)
    require(digest(archive) == row["archive_sha256"], "Archive changed on read")
    row["verified_files"] = len(expected)


def summary(rows):
    groups = {}
    for row in rows:
        if "verified_files" not in row:
            continue
        for op in ("create", "test", "extract"):
            key = f"{row['case']}/{row['build']}/{op}"
            group = groups.setdefault(key, {})
            for name in ("elapsed_ms", "mib_per_second", "job_peak_private_commit_bytes",
                         "peak_sampled_private_working_set_bytes"):
                group.setdefault(name, []).append(row[op][name])
    return {key: {name: distribution(values) for name, values in stats.items()}
            for key, stats in groups.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True, help="Trusted 0.18 obz.exe or native qzip.exe")
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=5)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("Require positive round count")
    builds = {key: cli.resolve(strict=True) for key in ("baseline", "candidate")
              if (cli := getattr(args, key))}
    require(len(set(builds.values())) == len(builds), "Cannot compare an executable to itself")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    data = dict(started=datetime.now(timezone.utc).isoformat(), rounds=args.rounds,
                scope="Process creation through CLI exit, including worker use. Level 5. "
                      "Read operations always use one baseline archive. No OS cache flush.",
                platform=platform_info(), complete=False, corpora={}, trials=[],
                builds={name: cli_binding(cli, name) for name, cli in builds.items()},
                scripts=measurement_sources())

    def save():
        data["statistics"] = summary(data["trials"])
        (out / "cli.json").write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")

    try:
        with temporary_data() as root:
            envs = {key: environment(root / key, False, None) for key in builds}
            for group in ("small", "mixed"):
                source = root / group
                expected = reference(group, source)
                for member in [*source.rglob("*"), source]:
                    os.utime(member, (1755473400, 1755473400))
                check_tree(source, expected)
                for kind in ("zip", "7z"):
                    case = f"{group}.{kind}"
                    archive = root / case
                    plain(builds["baseline"], create(archive, source / "payload"),
                          root, envs["baseline"])
                    aid = digest(archive)
                    data["corpora"][case] = dict(
                        archive_sha256=aid, compressed_bytes=archive.stat().st_size,
                        manifest_sha256=hashlib.sha256(
                            json.dumps(expected, sort_keys=True).encode()).hexdigest(),
                        files=len(expected), bytes=sum(item[0] for item in expected.values()))
                    for rep in range(1, args.rounds + 1):
                        order = list(builds)
                        if rep % 2:
                            order.reverse()
                        for key in order:
                            row = dict(case=case, rep=rep, build=key, archive_sha256=aid)
                            data["trials"].append(row)
                            with tempfile.TemporaryDirectory(dir=root) as work:
                                trial(Path(work), builds[key], envs[key], row,
                                      source / "payload", archive, expected)
                            print(case, key, rep, [row[op]["elapsed_ms"]
                                                  for op in ("create", "test", "extract")], flush=True)
                        save()
        for key, cli in builds.items():
            require(cli_binding(cli, key) == data["builds"][key], "Package changed")
        data["complete"] = True
    except Exception as error:
        data["error"] = repr(error)
        raise
    finally:
        save()


if __name__ == "__main__":
    main()
