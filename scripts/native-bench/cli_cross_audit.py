"""Replay a complete CLI crossover. No application or compiler is started."""
from __future__ import annotations

import argparse
from collections import defaultdict
from pathlib import Path

from cli_cross import CASES, order
from cli_launch import OPERATIONS, phases
from cli_variant_stage import ROLES, validate_layout
from cli_variants import ROOT, read, save
from host import digest, require
from metrics import distribution
from sensitivity import compiler_windows, instant


def control(data, check, reference, checked_hash, reference_hash):
    require(data["mode"] in ("probe", "full") and check["mode"] == "check"
            and all(d["complete"] is True and "error" not in d for d in (data, check, reference))
            and data["checked_sha256"] == checked_hash
            and data["reference_sha256"] == reference_hash, "Missing trial or reference")
    for item in (data, check):
        validate_layout(item)
    for key in ("release_sha256", "source_plan", "reference_sha256", "scripts", "names",
                "candidates", "corpora", "pinned", "commit", "version", "cli_version", "platform"):
        require(data[key] == check[key], "Different staging input " + key)
    require(data["corpora"] == reference["corpora"] and data["platform"] == reference["platform"]
            and data["pinned"] == reference["builds"]["candidate"]["package"],
            "Different runtime, machine or archive")
    require(data["rounds"] >= 2 and not data["rounds"] % 2, "Unbalanced paired rounds")


def verify_trials(data, watch):
    """Keep entire cohorts. Do not mix unpolluted pairs from different attempts."""
    cases = CASES if data["mode"] == "full" else CASES[:1]
    expected = [(case, rep, role) for case in cases
                for rep in range(1, data["rounds"]+1) for role in order(rep)]
    first, last, windows = watch
    start = instant(data["started"])
    end = instant(data["finished"])
    require(first <= start < end <= last, "Missing external observer coverage")
    warnings = []
    previous = start
    for leg in data["legs"]:
        begin, stop = instant(leg["started"]), instant(leg["finished"])
        require(previous <= begin < stop <= end, "Out-of-order leg")
        overlaps = sum(a <= stop and b >= begin for a, b, *_ in windows)
        if overlaps:
            warnings.append(dict(leg=leg["index"], observer_overlaps=overlaps))
        warm = [(case, 0, role) for case in cases for role in order(leg["index"])]
        for items, schedule in ((leg["trials"], expected), (leg["warmups"], warm)):
            require([(r["case"], r["rep"], r["build"]) for r in items] == schedule,
                    "Incomplete, misordered or duplicate trials")
        previous = begin
        for case in cases:
            for row in [*leg["warmups"], *leg["trials"]]:
                if row["case"] != case:
                    continue
                fixture = data["corpora"][case]
                require(row["verified_files"] == fixture["files"] and
                        row["archive_sha256"] == fixture["archive_sha256"],
                        "Different test input or missing output proof")
                complete = bool(row["rep"]) and data["mode"] == "full"
                if complete:
                    require(row["size"] == fixture["compressed_bytes"] and
                            row["produced_sha256"] == row["archive_sha256"], "Archive changed")
                operations = OPERATIONS if complete else ("test",)
                require(tuple(op for op in OPERATIONS if op in row) == operations,
                        "Unexpected operation set")
                opened, closed = instant(row["started"]), instant(row["ended"])
                require(previous <= opened < closed <= stop, "Overlapping trial")
                previous = opened
                for op in operations:
                    run = row[op]
                    launched, exited = instant(run["started_utc"]), instant(run["ended_utc"])
                    require(previous <= launched < exited <= closed and run["exit_code"] == 0
                            and run["job_total_processes"] > 0 and run["samples"]
                            and run["job_peak_private_commit_bytes"] > 0
                            and run["mib_per_second"] == fixture["bytes"] / (
                                1024**2 * run["elapsed_ms"] / 1000), "Invalid CLI samples")
                    previous = exited
                    if run["compilers"]:
                        warnings.append(dict(leg=leg["index"], case=case, rep=row["rep"],
                                             build=row["build"], operation=op,
                                             compilers=run["compilers"]))
                    else:
                        phases(run)
                previous = closed
        for name in ("warmups", "trials"):
            rows = leg[name]
            for one, two in zip(rows[::2], rows[1::2], strict=True):
                for op in OPERATIONS:
                    if op in one and one[op]["job_total_processes"] != two[op]["job_total_processes"]:
                        warnings.append(dict(leg=leg["index"], case=one["case"], rep=one["rep"],
                                             operation=op, different_job_sizes=True))
        previous = stop
    return warnings


def paired(data):
    """First calculate a delta within each leg, then match both slot directions."""
    rows = [leg["trials"] for leg in data["legs"]]
    groups = defaultdict(lambda: defaultdict(lambda: defaultdict(list)))
    ops = OPERATIONS if data["mode"] == "full" else ("test",)
    for index in range(0, len(rows[0]), 2):
        case = rows[0][index]["case"]
        first = rows[0][index]["build"]
        for op in ops:
            buckets = groups[f"{case}/{op}"]
            results = []
            for leg, trials in enumerate(rows):
                values = {}
                for row in trials[index:index+2]:
                    run = row[op]
                    values[row["build"]] = dict(**phases(run), throughput=run["mib_per_second"],
                                               peak_job_bytes=run["job_peak_private_commit_bytes"])
                left, right = (values[k] for k in ROLES)
                delta = {k: right[k]-left[k] for k in left}
                results.append(delta)
                for key, value in delta.items():
                    buckets[key]["baseline"].append(left[key])
                    buckets[key]["candidate"].append(right[key])
                    buckets[key]["paired_delta"].append(value)
                    buckets[key]["leg_"+str(leg)].append(value)
                    buckets[key][first+"_first"].append(value)
            one, two = results
            for key in one:
                buckets[key]["crossed_delta"].append((one[key]+two[key])/2)
                buckets[key]["slot_contrast"].append((one[key]-two[key])/2)
    return {tag: {metric: {kind: distribution(values) for kind, values in columns.items()}
                  for metric, columns in metrics.items()} for tag, metrics in groups.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("trial", "checked", "reference", "log", "out"):
        parser.add_argument("--" + key, type=Path, required=True)
    args = parser.parse_args()
    paths = {name: p.resolve(strict=name != "out") for name, p in vars(args).items()}
    require(all(p.is_relative_to(ROOT / "evidence") for p in paths.values()),
            "Use only local benchmark evidence")
    inputs = {k: digest(p) for k, p in paths.items() if k != "out"}
    data, check, ref = (read(paths[k]) for k in ("trial", "checked", "reference"))
    control(data, check, ref, inputs["checked"], inputs["reference"])
    warnings = verify_trials(data, compiler_windows(paths["log"]))
    stats = {} if warnings else paired(data)
    require(all(digest(paths[k]) == h for k, h in inputs.items()), "Evidence changed")
    save(paths["out"], dict(inputs=inputs, mode=data["mode"], names=data["names"],
                            warnings=warnings, statistics=stats, accepted=not warnings))
    require(not warnings, "Timing caveat. Preserve the attempt and rerun the full pair")
    for key, group in stats.items():
        print(key, {m: round(group[m]["crossed_delta"]["median"], 3)
                    for m in ("elapsed", "create_process", "post_resume")})


if __name__ == "__main__":
    main()
