"""Cross over two verified CLI images between identical paths.

Default mode checks staging and receipts offline. A timed probe runs only the
small.zip integrity test. Full mode retains all original create/test/extract
checks for four ordinary corpora. The two legs always use different slots and
balanced within-pair order. Never use a probe as a throughput result.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import tempfile

import cli_component
from benchmark import PARENT_SCRIPTS
from cli_launch import fixture
from cli_variant_stage import NAMES, ROLES, candidate, exchange, placements, staged, validate_layout
from cli_variants import ROOT, check_root, confirm, inspect_release, read, save, stamp
from host import SCRIPTS, digest, environment, require, temporary_data
from metrics import competing_compilers, platform_info
from throughput import check_tree, invoke, trial
from verify import validate_cli

CASES = ("small.zip", "small.7z", "mixed.zip", "mixed.7z")


def order(rep):
    return ROLES[::-1] if rep % 2 else ROLES


def corpus_reference(path, plan, checksum):
    require(path.is_relative_to(ROOT / "evidence") and path.name == "cli.json" and
            digest(path) == checksum, "Expected a reviewed throughput reference")
    ref = read(path)
    require(ref["complete"] is True and "error" not in ref and ref["rounds"] >= 2
            and tuple(ref["builds"]) == ROLES and tuple(ref["corpora"]) == CASES
            and ref["builds"]["candidate"]["package"] == plan["release"]["package"],
            "Different release or incomplete CLI reference")
    print("Validating saved CLI reference only", flush=True)
    require(not validate_cli(ref), "Reference has timing warnings")
    require(all(row["produced_sha256"] == row["archive_sha256"] for row in ref["trials"]),
            "Inputs must have reproducible archive bytes")
    return ref


def sources():
    local = ("benchmark.py", "native_images.py", "metrics.py", "host.py", "throughput.py", "cli_launch.py",
             "cli_variants.py", "cli_variant_stage.py", "cli_cross.py", "verify.py")
    shared = (*PARENT_SCRIPTS, "native_build.py", "audit_pe_security.py")
    return {**{n: digest(Path(__file__).with_name(n)) for n in (*local, "cli_component.py")},
            **{"component-src/" + n: h for n, h in cli_component.inputs().items()},
            **{n: digest(SCRIPTS / n) for n in shared}}


def checked_launch(exe, env, directory, corpus, case, item, mode):
    source, archive, expected = item
    require(digest(archive) == corpus["archive_sha256"], "Fixture changed before operation")
    row = dict(case=case, started=stamp(), archive_sha256=corpus["archive_sha256"])
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        work = Path(tmp).resolve()
        require(work.parent == directory, "Test directory moved")
        if mode == "probe":
            row["test"] = invoke(exe, ["test", archive], work, env, corpus["bytes"])
            check_tree(source.parent, expected)
            row["verified_files"] = len(expected)
        else:
            trial(work, exe, env, row, source, archive, expected)
            require(row["produced_sha256"] == row["archive_sha256"]
                    and row["size"] == corpus["compressed_bytes"], "Archive bytes differ")
    require(digest(archive) == corpus["archive_sha256"] and row["verified_files"] == corpus["files"],
            "Original archive or input changed")
    row["ended"] = stamp()
    return row


def exercise(plan, mode, rounds, builds, leg):
    executables = {role: Path(builds[role]["path"]) for role in ROLES}
    cases = CASES if mode == "full" else CASES[:1]
    for case in cases:
        with temporary_data() as directory:
            expected = plan["corpora"][case]
            setup = environment(directory / "setup", False, None)
            envs = {r: environment(directory / r, False, None) for r in ROLES}
            setup_order = order(leg["index"])
            sample = fixture(directory, case, executables[setup_order[0]], setup, expected)
            # Warm each verified CLI on precisely the fixture subsequently read.
            for role in setup_order:
                warm = checked_launch(executables[role], envs[role], directory, expected,
                                      case, sample, "probe")
                leg["warmups"].append(dict(**warm, build=role, rep=0))
            for rep in range(1, rounds + 1):
                for role in order(rep):
                    row = checked_launch(executables[role], envs[role], directory, expected,
                                         case, sample, mode)
                    leg["trials"].append(dict(**row, build=role, rep=rep))
            print("Finished", case, rounds, "pairs", flush=True)


def checked_plan(root, path, names, reference_digest):
    # No compiler processes during timed runs, including version probes.
    require(path and path.is_relative_to(ROOT / "evidence") and path.name == "cross.json",
            "Supply a completed check for the same pair")
    check = read(path)
    plan = read(root / "plan.json")
    require(check["mode"] == "check" and check["complete"] is True and "error" not in check
            and check["source_plan"] == digest(root / "plan.json") and check["names"] == names
            and check["reference_sha256"] == reference_digest and check["scripts"] == sources()
            and check["release_sha256"] == plan["receipt_sha256"], "Stale pair check")
    validate_layout(check)
    _, actual = inspect_release(ROOT / plan["receipt"], plan["receipt_sha256"])
    require(actual == plan["release"] and check["candidates"] == [
        candidate(root, plan, name)[1] for name in names], "Different runtime or candidates")
    return plan


def run(root, names, mode, rounds, ref, reference_digest, destination, checked):
    def inspect_inputs():
        if mode == "check":
            return confirm(root)
        return checked_plan(root, checked, names, reference_digest)

    plan = inspect_inputs()
    original = corpus_reference(ref, plan, reference_digest)
    candidates = [candidate(root, plan, name) for name in names]
    inputs = [record["image"]["sha256"] for _, record in candidates]
    require(names[0] == names[1] or inputs[0] != inputs[1], "Duplicate CLI under different names")
    require(rounds >= 2 and rounds % 2 == 0, "Use even paired rounds in both legs")
    if mode != "check":
        require(not competing_compilers(), "Busy host. Wait before measuring")
    require(destination.is_relative_to(ROOT / "evidence") and destination != ROOT / "evidence"
            and not destination.is_relative_to(root), "Use a new local evidence directory")
    result = dict(started=stamp(), complete=False, mode=mode, rounds=rounds if mode != "check" else 0,
                  scope="No production changes. Two alternating-order legs, same two absolute paths. "
                        "Check mode only stages and reads files. Probe runs test on small.zip. "
                        "Full uses four verified corpora. No cache purge or system changes.",
                  version=plan["version"], cli_version=plan["cli_version"], commit=plan["commit"],
                  release_sha256=plan["receipt_sha256"], source_plan=digest(root / "plan.json"),
                  reference_sha256=reference_digest, scripts=sources(), names=names,
                  checked_sha256=digest(checked) if checked else None,
                  candidates=[record for _, record in candidates],
                  corpora=original["corpora"], pinned=plan["release"]["package"], legs=[])
    destination.mkdir(parents=True, exist_ok=False)
    try:
        # Win32MonitorInfo contains tuples, while the recorded JSON has arrays.
        result["platform"] = json.loads(json.dumps(platform_info()))
        require(result["platform"] == original["platform"], "Different reference machine")
        with staged(root, plan, candidates) as (area, expected):
            for i in range(2):
                builds = placements(area, expected, i)
                leg = dict(index=i, started=stamp(), builds=builds, warmups=[], trials=[])
                result["legs"].append(leg)
                if mode != "check":
                    exercise(original, mode, rounds, builds, leg)
                require(placements(area, expected, i) == builds, "CLI changed while running")
                leg["finished"] = stamp()
                if not i:
                    exchange(area, inputs, expected)
        require(inspect_inputs() == plan and sources() == result["scripts"]
                and (not checked or digest(checked) == result["checked_sha256"])
                and digest(ref) == reference_digest and all(
                    candidate(root, plan, name)[1] == record
                    for name, record in zip(names, result["candidates"], strict=True)),
                "Experiment inputs changed")
        validate_layout(result)
        result["complete"] = True
    except BaseException as error:
        result["error"] = repr(error)
        raise
    finally:
        result["finished"] = stamp()
        save(destination / "cross.json", result)
    print("Verified both paths", *names, mode, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--sha256", required=True, help="Reviewed cli.json SHA-256")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--pair", nargs=2, choices=NAMES, required=True)
    parser.add_argument("--mode", choices=("check", "probe", "full"), default="check")
    parser.add_argument("--rounds", type=int, default=10, help="Pairs per case and leg")
    parser.add_argument("--checked", type=Path, help="Check-mode cross.json for this exact pair")
    args = parser.parse_args()
    if (args.mode == "check") == bool(args.checked):
        parser.error("Pass --checked only for probe and full")
    run(check_root(args.root), args.pair, args.mode, args.rounds,
        args.reference.resolve(strict=True), args.sha256, args.out.resolve(),
        args.checked.resolve(strict=True) if args.checked else None)


if __name__ == "__main__":
    main()
