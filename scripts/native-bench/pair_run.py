"""Run ordinary generated inputs on isolated private desktops in alternating order."""
import argparse
from contextlib import nullcontext
import json
from pathlib import Path

from creation_controls import read_prefs, seed
from host import digest, require, temporary_data
from metrics import platform_info
from native_pair import PREFERENCES, bind, compiler_report, now, packages, plan, save, sources
from pair_audit import header
from workbench import launch


def execute(out, builds, test, rounds, scenario, modules, summarize, audit, pins=None):
    schedule = list(plan(rounds))
    out.mkdir(parents=True, exist_ok=False)
    receipt = out / (test + "-pairs.json")
    report = dict(start_utc=now(), platform=platform_info(), scripts=sources(modules),
                  builds=bind(builds, out), rounds=rounds, test=test,
                  preferences=PREFERENCES,
                  trials=[], complete=False, **scenario.controls())
    packages(out, report["builds"], pins)
    report["plan_sha256"] = save(out / "plan.json", header(report))
    try:
        with temporary_data() as root:
            inputs = scenario.prepare(root)
            require(scenario.identity(inputs) == report["archive"], "Unexpected test fixture")
            for index, role in schedule:
                name = f"{index:03}-{role}"
                folder = out / name
                folder.mkdir()
                profile = root / name
                seed(profile, **report["preferences"])
                row = dict(round=index, role=role, sha256=report["builds"][role]["sha256"],
                           preferences=read_prefs(profile), started_utc=now())
                report["trials"].append(row)
                try:
                    require(row["preferences"] == report["preferences"], "Unseeded private profile")
                    with getattr(scenario, "stage", nullcontext)(inputs) as files:
                        with launch(builds[role], files, profile, folder, row) as w:
                            scenario.measure(w, files, row)
                            row["endWindow"] = w.app.info(w.hwnd)
                        row["ended_utc"] = now()
                        scenario.finish(files, row)
                        row["archive"] = scenario.identity(files)
                        require(row["archive"] == report["archive"], "Original changed")
                    row["status"] = "passed"
                    print(test, name, row["runs"][0]["lifetime_ms"], flush=True)
                except Exception as error:
                    row.update(status="failed", error=str(error), failed_utc=now())
                    raise
                finally:
                    row["case_sha256"] = save(folder / "case.json",
                                              dict(plan=report["plan_sha256"], trial=row))
        require(report["platform"] == platform_info() and report["builds"] == bind(builds),
                "Host or portable build changed")
        report.update(complete=True, end_utc=now(), summary=summarize(report))
        audit(out, report, pins)
    except Exception as error:
        report.update(complete=False, error=str(error), end_utc=now())
        save(receipt, report)
        raise
    save(receipt, report)
    return receipt


def main(description, tests, modules, summarize, audit):
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("--test", choices=tests)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--rounds", type=int)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--pins", nargs=2, metavar=("BASE_SHA256", "CANDIDATE_SHA256"),
                        help="Trusted build.json digests, in role order")
    parser.add_argument("--audit", type=Path)
    parser.add_argument("--log", type=Path, help="Completed observe_compilers.ps1 log for offline audit")
    parser.add_argument("--strict", action="store_true",
                        help="Require two pinned Releases, balanced pairs and clean compiler coverage")
    args = parser.parse_args()
    if args.audit:
        if any(x is not None for x in (args.test, args.baseline, args.candidate, args.out, args.rounds)):
            parser.error("Do not mix --audit and launch arguments")
        if args.strict and not (args.pins and args.log):
            parser.error("Strict offline audit requires --pins and --log")
        receipt = args.audit.resolve(strict=True)
    else:
        if args.strict or args.log or not all((args.test, args.baseline, args.candidate, args.out)):
            parser.error("Provide --test --baseline --candidate --out. Use --strict/--log only with --audit")
        builds = dict(baseline=args.baseline.resolve(strict=True), candidate=args.candidate.resolve(strict=True))
        rounds = args.rounds if args.rounds is not None else 10
        receipt = execute(args.out.resolve(), builds, args.test, rounds, tests[args.test],
                          modules, summarize, audit, args.pins)
    report = json.loads(receipt.read_bytes())
    audit(receipt.parent, report, args.pins)
    print(receipt.name, digest(receipt), json.dumps(report["summary"], ensure_ascii=False))
    compiler_report(report, args.log, args.strict)
