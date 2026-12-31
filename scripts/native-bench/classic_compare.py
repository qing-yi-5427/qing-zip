"""Preflight and audit the existing 0.18.0 / GPUI benchmark drivers.

No application launch, desktop switch, tracking service or system modification.
Use --prepare before starting observe_compilers.ps1. After the observer exits,
supply its original run and the printed --plan-sha256. --strict rejects any
contaminated or incomplete case without discarding other cases' diagnostics.
"""
from __future__ import annotations

import argparse
from collections import Counter
import json
from pathlib import Path

from classic_diagnostics import details, monitor
from classic_inputs import (CASES, CLI_DIGEST, GUI, ROUNDS, check_builds, check_receipt,
                            destination, prepare_host, primary, sources)
from classic_session import samples, session_span
from host import digest, require
from native_pair import check_json, now, save
from sensitivity import compiler_windows, instant, span
from verify import read, validate_cli, validate_run


def inputs(run, candidate, pin):
    return dict(schema=1, run=run, rounds=ROUNDS, gui_inputs=GUI, cli_inputs=CLI_DIGEST,
                sources=sources(), packages=check_builds(candidate, pin))


def prepare(args, folder):
    require(not folder.exists(), "Use a new run name to preserve all earlier evidence")
    plan = inputs(args.run, args.candidate, args.pin)
    plan.update(host=prepare_host(), cases=args.cases, prepared_utc=now())
    folder.mkdir()
    sha = save(folder / "plan.json", plan)
    print("plan", sha, "commit", plan["packages"]["candidate_commit"],
          "identical runtime files", plan["packages"]["runtime_files"], flush=True)


def audit_case(path, case, plan, watch, previous, session):
    cli = case == "cli"
    sha = digest(path)
    data = read(path)
    check_receipt(data, case, plan)
    require(instant(data["started"]) >= previous, "Out-of-order or overlapping benchmark cases")
    warnings = Counter(validate_cli(data) if cli else validate_run(path, data))
    compiler = monitor(data, cli, watch)
    if not compiler["fully_watched"]:
        warnings["outside observer window"] += 1
    if compiler["compiler_pids"] or compiler["compiler_names"]:
        warnings["compiler in case, including setup or calibration"] += 1
    state = session_span(session, instant(data["started"]), instant(compiler["ended_utc"]))
    if not state["covered"] or state["max_gap_seconds"] > 2.5 or len(state["flags"]) != 1:
        warnings["uncertain or mixed session state"] += 1
    state["trials"] = []
    for row in data["trials"]:
        runs = ("create", "test", "extract") if cli else (None,)
        for op in runs:
            interval = span(row[op] if op else row)
            state["trials"].append(dict(case=row["case"], rep=row["rep"], role=row["build"],
                                        stage=op or row["phase"], **session_span(session, *interval)))
    analysis = details(path, data, cli, compiler, warnings, plan["packages"]["candidate_manifest_sha256"])
    require(digest(path) == sha, "Receipt changed during audit")
    return dict(receipt_sha256=sha, strict_eligible=not warnings, warnings=warnings,
                compiler=compiler, session=state, **analysis)


def audit(args, folder):
    plan_path = folder / "plan.json"
    require(digest(plan_path) == args.plan_sha256, "Untrusted comparison plan")
    plan = json.loads(plan_path.read_bytes())
    expected = inputs(args.run, args.candidate, args.pin)
    require(all(plan[k] == value for k, value in expected.items()), "Inputs changed after preflight")
    primary(plan["host"]["platform"])
    require(plan["cases"] and len(set(plan["cases"])) == len(plan["cases"]) and
            set(plan["cases"]) <= set(CASES), "Unexpected planned cases")
    log = folder / "compiler-observations.txt"
    log_hash = digest(log)
    watch = compiler_windows(log)
    session_log = folder / "session-observations.txt"
    session_sha = digest(session_log)
    session = samples(session_log)
    previous = instant(plan["prepared_utc"])
    require(previous <= watch[0], "Observer started before the trusted preflight")
    result = dict(plan_sha256=args.plan_sha256, log_sha256=log_hash, session_sha256=session_sha,
                  observer_start=watch[0].isoformat(), observer_end=watch[1].isoformat(),
                  observer_events=len(watch[2]), cases={})
    for case in plan["cases"]:
        name = "cli-01/cli.json" if case == "cli" else f"gui-01-{case}/run.json"
        path = folder / name
        try:
            outcome = audit_case(path, case, plan, watch, previous, session)
            previous = instant(outcome["compiler"]["ended_utc"])
        except (OSError, ValueError, RuntimeError, KeyError, IndexError, TypeError, ArithmeticError) as error:
            outcome = dict(strict_eligible=False, error=repr(error),
                           receipt_sha256=digest(path) if path.is_file() else None)
        result["cases"][case] = outcome
        print(case, "eligible" if outcome["strict_eligible"] else "ineligible",
              outcome.get("error", outcome.get("warnings")), flush=True)
    require(digest(session_log) == session_sha and digest(log) == log_hash and
            digest(plan_path) == args.plan_sha256,
            "Plan or compiler log changed during audit")
    result["session_flags"] = sorted({v for outcome in result["cases"].values()
                                      for v in outcome.get("session", {}).get("flags", [])})
    valid = (len(result["session_flags"]) == 1 and
             all(item["strict_eligible"] for item in result["cases"].values()))
    result["strict_eligible"] = valid
    path = folder / "diagnostics.json"
    if args.recheck:
        check_json(path, result, args.recheck)
        print("rechecked", args.recheck)
    else:
        print("diagnostics", save(path, result))
    require(not args.strict or valid, "Incomplete, contaminated or failed case. Preserve this batch.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--prepare", action="store_true")
    mode.add_argument("--audit", action="store_true")
    parser.add_argument("--candidate", required=True, type=Path, help="Trusted portable qing-zip.exe")
    parser.add_argument("--pin", required=True, help="Expected native build.json SHA-256")
    parser.add_argument("--run", required=True, help="Dedicated evidence/baseline/ folder name")
    parser.add_argument("--cases", choices=CASES, nargs="+", help="Cases in execution order")
    parser.add_argument("--plan-sha256")
    parser.add_argument("--strict", action="store_true")
    parser.add_argument("--recheck", help="Reproduce an existing diagnostics.json by SHA-256")
    args = parser.parse_args()
    folder = destination(args.run)
    if args.prepare:
        if args.strict or args.plan_sha256 or args.recheck:
            parser.error("Audit options cannot be used in preflight")
        args.cases = args.cases or list(CASES)
        if len(set(args.cases)) != len(args.cases):
            parser.error("Use a separate batch for repeated cases")
        prepare(args, folder)
    else:
        if args.cases or not args.plan_sha256:
            parser.error("Audit takes its cases from --plan-sha256")
        audit(args, folder)


if __name__ == "__main__":
    main()
