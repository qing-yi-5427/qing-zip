"""Diagnose suspended creation separately from runtime in a matched CLI pair.

Supply both trusted executables explicitly. The previous CLI receipt only pins
build and corpus identity. This run is intentionally a small ZIP-only subset.
It is separate from the complete desktop and CLI comparison.
"""
from __future__ import annotations

import argparse
from collections import defaultdict
from datetime import datetime, timezone
import hashlib
import json
import math
import os
from pathlib import Path
import tempfile

from host import SCRIPTS, digest, environment, require, temporary_data
from metrics import competing_compilers, distribution, platform_info
from throughput import PAIR, check_tree, cli_binding, create, plain, reference, trial


ROLES = ("baseline", "candidate")
OPERATIONS = ("create", "test", "extract")
CASES = ("small.zip", "mixed.zip")


def phases(row):
    """Only the interval before ResumeThread is guaranteed to precede user code."""
    require(row["resume_previous_count"] == 1, "Root did not start suspended exactly once")
    require(row["exit_code"] == 0 and row["job_total_processes"] >= 1,
            "Process or Job accounting failed")
    require(not row["compilers"], "Concurrent compiler invalidated the sample")
    stamps = row["launch_ms"]
    times = [stamps[name] for name in ("before_create", "created_suspended",
                                       "job_assigned", "before_resume", "resume_returned")]
    elapsed = row["elapsed_ms"]
    require(all(math.isfinite(t) and t >= 0 for t in [*times, elapsed])
            and times == sorted(times) and times[-1] <= elapsed,
            "Invalid launch timing boundaries")
    begin, created, assigned, resume, returned = times
    return dict(elapsed=elapsed, before_create=begin,
                create_process=round(created - begin, 6),
                inherit_cleanup_and_job=round(assigned - created, 6),
                sampler_setup=round(resume - assigned, 6), pre_resume=resume,
                resume_call=round(returned - resume, 6),
                post_resume=round(elapsed - returned, 6),
                first_sample=row["samples"][0]["elapsed_ms"])


def paired_summary(data):
    """Preserve launch order and compute signed per-pair deltas before quantiles."""
    rows = iter(data["trials"])
    aggregates = defaultdict(lambda: defaultdict(lambda: defaultdict(list)))
    for case in CASES:
        for rep in range(1, data["rounds"] + 1):
            pair = {}
            for role in (ROLES[::-1] if rep % 2 else ROLES):
                row = next(rows, None)
                ref = data["corpora"][case]
                require(row and (row["case"], row["rep"], row["build"]) == (case, rep, role),
                        "Missing, duplicate or misordered CLI launch")
                require(row["archive_sha256"] == ref["archive_sha256"]
                        and row["verified_files"] == ref["files"], "Input or output mismatch")
                pair[role] = row
            for operation in OPERATIONS:
                old = phases(pair["baseline"][operation])
                new = phases(pair["candidate"][operation])
                for tag in ("all", operation, case + "/" + operation):
                    for name in old:
                        group = aggregates[tag][name]
                        group["baseline"].append(old[name])
                        group["candidate"].append(new[name])
                        group["paired_delta"].append(round(new[name] - old[name], 6))
    require(next(rows, None) is None, "Unexpected additional CLI launch")
    return {tag: {name: {role: distribution(values) for role, values in group.items()}
                  for name, group in names.items()} for tag, names in aggregates.items()}


def fixture(root, case, baseline, env, corpus):
    group = case.split(".")[0]
    source = root / group
    expected = reference(group, source)
    for member in [*source.rglob("*"), source]:
        os.utime(member, (1755473400, 1755473400))
    check_tree(source, expected)
    manifest = hashlib.sha256(json.dumps(expected, sort_keys=True).encode()).hexdigest()
    require(manifest == corpus["manifest_sha256"] and len(expected) == corpus["files"],
            "Source manifest changed since the paired CLI run")
    archive = root / case
    plain(baseline, create(archive, source / "payload"), root, env)
    require(digest(archive) == corpus["archive_sha256"], "Baseline archive bytes changed")
    return source / "payload", archive, expected


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", type=Path, required=True, help="Completed paired cli.json")
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=6)
    args = parser.parse_args()
    if args.rounds < 2 or args.rounds % 2:
        parser.error("Use an even number of rounds to balance which package launches first")
    original = json.loads(args.reference.read_bytes())
    require(original["complete"] and set(original["builds"]) == set(ROLES),
            "Need a complete two-build CLI receipt")
    builds = {role: getattr(args, role).resolve(strict=True) for role in ROLES}
    require(len(set(builds.values())) == 2, "Use distinct portable CLIs")
    identities = {role: cli_binding(path, role) for role, path in builds.items()}
    for role in ROLES:
        require(identities[role]["package"] == original["builds"][role]["package"]
                and identities[role]["sha256"] == original["builds"][role]["sha256"],
                f"{role} portable build differs from the reference")
    require(not competing_compilers(), "Pause builds before running the diagnostic")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    data = dict(started=datetime.now(timezone.utc).isoformat(), complete=False,
                diagnostic=True, reference_sha256=digest(args.reference),
                scope="Elapsed milliseconds from the unchanged throughput timer. "
                      "CreateProcess includes Python and Windows API overhead. "
                      "First sample can race ResumeThread. No cache flush. ZIP only.",
                platform=platform_info(), builds=identities, rounds=args.rounds,
                corpora={case: original["corpora"][case] for case in CASES}, trials=[],
                scripts={p.name: digest(p) for p in [
                    PAIR, SCRIPTS / "archive_process_metrics.py", *Path(__file__).parent.glob("*.py")]})

    def save():
        (out / "launch.json").write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")

    try:
        with temporary_data() as root:
            envs = {role: environment(root / role, False, None) for role in ROLES}
            for case in CASES:
                corpus = data["corpora"][case]
                inputs = fixture(root, case, builds["baseline"], envs["baseline"], corpus)
                for rep in range(1, args.rounds + 1):
                    for role in (ROLES[::-1] if rep % 2 else ROLES):
                        row = dict(case=case, rep=rep, build=role,
                                   archive_sha256=corpus["archive_sha256"])
                        data["trials"].append(row)
                        with tempfile.TemporaryDirectory(dir=root) as work:
                            trial(Path(work), builds[role], envs[role], row, *inputs)
                        times = [round(phases(row[op])["create_process"], 3)
                                 for op in OPERATIONS]
                        print(case, rep, role, "CreateProcess ms", times, flush=True)
                    save()
        for role, path in builds.items():
            require(cli_binding(path, role) == identities[role], "Portable package was modified")
        data["statistics_ms"] = paired_summary(data)
        data["complete"] = True
    except Exception as error:
        data["error"] = repr(error)
        raise
    finally:
        data["finished"] = datetime.now(timezone.utc).isoformat()
        save()


if __name__ == "__main__":
    main()
