"""Run reviewed everyday scenarios on non-activating private desktops.

Defaults to validating inputs only. The review is specific to ordinary local
files at 144 DPI / 160 Hz. Never run untrusted executables. No Explorer input,
installation, system clipboard, or special-filesystem tests are scheduled.
"""
from __future__ import annotations

import argparse
from collections import Counter
import json
import hashlib
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import tomllib

from audit_workbench import audit, check, digest
from classic_inputs import ROOT, check_builds

HERE = Path(__file__).resolve().parent
EVIDENCE = ROOT / "evidence"
REVIEWED = "0d802bb418630d99e335c92f50f28167caed06f487ae90aac05f5859daf01864"
PRIVATE_TEXT = {"workbench_hash_copy", "workbench_preview_selection", "workbench_archive_paths",
                "workbench_edit_menu", "workbench_conflict_copy", "workbench_copy_outputs"}
GATE = "QING_TEST_PRIVATE_TEXT_SHA256"


def ordinary(path=HERE / "ordinary_cases.toml"):
    source = path.read_text(encoding="utf-8")
    check(hashlib.sha256(source.encode()).hexdigest() == REVIEWED,
          "Review the complete scenario list before changing its digest")
    return tomllib.loads(source)


def cases_for(groups, selected):
    check(selected and len(set(selected)) == len(selected), "Empty or repeated group")
    result = {}
    for group in selected:
        check(group in groups, "Unknown group")
        for name, value in groups[group].items():
            check(re.fullmatch(r"(?:workbench|browser|preview)(?:_[a-z0-9_]+)?", name)
                  and name not in result and name not in {
                      "workbench_windows", "workbench_notices", "workbench_drop",
                      "workbench_contrast", "workbench_integration_review"},
                  "Unexpected or repeated driver " + name)
            cases = value.split()
            check(cases and len(set(cases)) == len(cases) and "partial" not in cases
                  and all(re.fullmatch("[a-z0-9_]+", case) for case in cases),
                  "Unexpected or repeated scenario in " + name)
            driver = HERE / (name + ".py")
            check(driver.is_file() and driver.resolve() == driver, "Missing regular driver " + name)
            result[name] = cases
    return result


def directory(path):
    check(path.resolve(strict=True) == path and path.is_dir() and
          not (getattr(path.lstat(), "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT),
          "Expected a plain directory " + str(path))
    return path


def target(name):
    # Minimum two segments to avoid reserved Windows device names.
    check(re.fullmatch("[a-z][a-z0-9]*-[a-z0-9_-]{1,48}", name), "Unexpected run label")
    return directory(EVIDENCE) / name


def child_env(scratch, private_text):
    env = os.environ.copy()
    env.pop(GATE, None)
    env.update(TEMP=str(scratch), TMP=str(scratch), TMPDIR=str(scratch),
               PYTHONDONTWRITEBYTECODE="1", QING_ZIP_ISOLATED="1")
    if private_text is not None:
        check(isinstance(private_text, str) and re.fullmatch("[0-9a-f]{64}", private_text),
              "Invalid private text SHA-256")
        env[GATE] = private_text
    return env


def driver_hashes():
    return {p.name: digest(p) for p in sorted(HERE.glob("*.py"))}


def save(path, data):
    with path.open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(data, stream, indent=2, ensure_ascii=False)
        stream.write("\n")


def inspect(out, suite, cases, expected):
    directory(out / suite)
    sha, found, counts, receipt = audit(EVIDENCE, f"{out.name}/{suite}", pixels=True)
    check(expected == sha and found == set(cases), f"Wrong build or scenario set in {suite}")
    details = json.loads((out / suite / "workbench.json").read_bytes())
    check(list(details["cases"]) == cases, "Scenario order changed in " + suite)
    invalidations = sum(len(r.get("fragment_invalidations", []))
                        for case in details["cases"].values() for r in case["runs"])
    return dict(cases=cases, totals=dict(counts), receipt_sha256=receipt,
                log_sha256=digest(out / (suite + ".log")), selection_invalidations=invalidations)


def execute(out, exe, plan, private_text):
    expected = plan["gui_sha256"]
    suites = plan["suites"]
    check(isinstance(expected, str) and re.fullmatch("[0-9a-f]{64}", expected),
          "Invalid executable SHA-256")
    if private_text is not None or set(suites) & PRIVATE_TEXT:
        check(expected == private_text, "Confirm app-private text paths using --private-text-sha256")
    drivers = driver_hashes()
    out.mkdir()
    directory(out)
    save(out / "plan.json", dict(plan, drivers=drivers))
    scratch = out / "scratch"
    scratch.mkdir()
    report = {"plan_sha256": digest(out / "plan.json"), "passed": {}, "failed": {}}
    for suite, cases in suites.items():
        check(digest(exe) == expected and driver_hashes() == drivers, "Inputs changed")
        env = child_env(directory(scratch), private_text if suite in PRIVATE_TEXT else None)
        print(f"{suite} ({len(cases)})", end=" ", flush=True)
        with (out / (suite + ".log")).open("xb") as log:
            proc = subprocess.run([sys.executable, "-B", "-X", "utf8", str(HERE / (suite + ".py")),
                                   "--exe", str(exe), "--out", str(out / suite), "--cases", *cases],
                                  cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            check(proc.returncode == 0, "Driver exit " + str(proc.returncode))
            report["passed"][suite] = inspect(out, suite, cases, expected)
        except (OSError, KeyError, TypeError, RuntimeError, ValueError) as exc:
            report["failed"][suite] = str(exc)
            print("FAILED", exc, flush=True)
        else:
            print("passed", flush=True)
    check(drivers == driver_hashes(), "Drivers changed during run")
    save(out / "summary.json", report)
    check(not report["failed"], f"Failures retained in {out}")


def verify(out, plan):
    directory(out)
    saved = json.loads((out / "plan.json").read_bytes())
    report = json.loads((out / "summary.json").read_bytes())
    drivers = saved.pop("drivers")
    check(saved == plan and drivers and report["plan_sha256"] == digest(out / "plan.json"),
          "Plan mismatch")
    suites = plan["suites"]
    check(not report["failed"] and list(report["passed"]) == list(suites), "Incomplete run")
    totals = Counter()
    for suite, cases in suites.items():
        checked = inspect(out, suite, cases, plan["gui_sha256"])
        check(checked == report["passed"][suite], "Summary mismatch " + suite)
        totals.update(checked["totals"])
    print(dict(totals), "summary.json", digest(out / "summary.json"))


def main():
    groups = ordinary()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--pin", required=True, help="Independently verified local build.json SHA-256")
    parser.add_argument("--groups", nargs="+", choices=list(groups), default=list(groups))
    parser.add_argument("--private-text-sha256", help="Reviewed GUI executable SHA-256")
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--run", metavar="LABEL", help="New folder name under evidence")
    action.add_argument("--verify", metavar="LABEL", help="Audit existing evidence without launching")
    args = parser.parse_args()
    cases = cases_for(groups, args.groups)
    exe = args.candidate.resolve(strict=True)
    packages = check_builds(exe, args.pin)
    expected = packages["builds"]["gui"]["candidate"]["sha256"]
    plan = dict(schema=1, suite_list_sha256=REVIEWED, manifest_sha256=args.pin,
                gui_sha256=expected, commit=packages["candidate_commit"],
                baseline_manifest_sha256=packages["baseline_manifest_sha256"],
                groups=args.groups, suites=cases)
    print(f"{len(cases)} suites, {sum(map(len, cases.values()))} cases, {expected}", flush=True)
    if args.run:
        out = target(args.run)
        execute(out, exe, plan, args.private_text_sha256)
        check(check_builds(exe, args.pin) == packages, "Builds changed during run")
        verify(out, plan)
    elif args.verify:
        verify(target(args.verify), plan)
    else:
        print("Preflight only. No program launched.")


if __name__ == "__main__":
    main()
