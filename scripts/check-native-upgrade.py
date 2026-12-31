"""Rehearse a pinned x64 upgrade offline without running Setup or its payload.

Only the reviewed project extractor and the local read-only package audit
consume archives. A Rust test harness switches ordinary bytes in a new private
temp directory. Its installer records exist only in memory.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import tempfile

from native_build import ROOT, TARGET, numeric_version, sha
from native_installer import (DEPLOY, GUARD, OLD_PORTABLE, OLD_SETUP, PAYLOAD, PLUGINS,
                              extract_legacy, extract_setup, unpack)
from native_package import reviewed_layout

TEST = "tests::simulation::release_plan::pinned_release"
LEGACY = "scripts/native-deploy/legacy-0.18.0.sha256"
INPUTS = ("scripts/installer.nsi", "scripts/native_installer.py", "scripts/native-payload.txt",
          "scripts/native-deploy/Cargo.toml", "scripts/native-deploy/Cargo.lock", LEGACY,
          *(f"scripts/native-deploy/src/{name}.rs"
            for name in ("main", "catalog", "files", "registration", "retired_python", "update")))


def require(ok, message):
    if not ok:
        raise ValueError(message)


def load_candidate(directory, expected, allow_older_inputs, receipt):
    raw = (directory / "build.json").read_bytes()
    require(hashlib.sha256(raw).hexdigest() == expected, "Unexpected build.json digest")
    build = json.loads(raw)
    version = build["version"]
    numeric_version(version)
    require(build["target"] == TARGET and build["dirty"] is False
            and re.fullmatch("[a-f0-9]{40}", build["start_commit"])
            and build["start_commit"] == build["end_commit"], "Expected a clean native x64 build")
    require(build["files"].keys() == reviewed_layout(), "Different native package layout")
    inputs = {name: sha(ROOT / name) for name in INPUTS}
    different = sorted(name for name, digest in inputs.items() if build["inputs"].get(name) != digest)
    receipt.update(candidate_version=version, candidate_commit=build["start_commit"],
                   build_sha256=expected, checked_inputs=inputs, different_inputs=different)
    require(LEGACY not in different, "Legacy catalog has changed")
    require(not different or allow_older_inputs and "-" in version.split("+", 1)[0],
            f"Candidate and tested deployment inputs differ: {different}")
    # Reuse the package audit's byte checks. This includes the x64 executable
    # copies, engine sources ZIP, stage, portable ZIP, setup and all sidecars.
    audit = runpy.run_path(str(ROOT / "scripts/audit-native-build.py"))
    audit["artifacts"](directory, build)
    receipt["artifacts"] = build["artifacts"]
    return build


def extract_candidate(directory, build, work):
    stem = "qing-zip-" + build["version"]
    setup = directory / (stem + "-setup.exe")
    unpacked = work / "native"
    guard = build["nsis"]["deployment_helper"]
    actual, extras = extract_setup(setup, build["files"], guard, unpacked)
    require({name: actual[name] for name in extras} == build["nsis_extras"],
            "Different installer bootstrap members")
    nested = unpack(unpacked / PAYLOAD / "Uninstall.exe", work / "uninstaller")
    require(nested == {name: actual[name] for name in PLUGINS | {GUARD}},
            "Different removal helper or installer plugins")
    files = {**build["files"], "Uninstall.exe": actual["Uninstall.exe"]}
    (work / "candidate.sha256").write_text(
        "".join(f"{digest}  {name}\n" for name, digest in sorted(files.items())), encoding="utf-8")
    (work / "candidate.version").write_text(build["version"], encoding="ascii")
    return files


def expected_checks(old, new, receipt):
    retained = sorted(name for name in old if new.get(name) == old[name])
    added = sorted(new.keys() - old.keys())
    retired = sorted(old.keys() - new.keys())
    changed = sorted(name for name in old.keys() & new.keys() if old[name] != new[name])
    receipt.update(added=added, retired=retired, replaced=changed, unchanged=retained,
                   old_files=old, new_files=new)
    # In-place conversion updates DisplayVersion and adds NativePackageFiles.
    # New installation and full removal change all eleven owned values.
    return dict(upgrade_faults=len(changed) * 2 + len(added) + len(retired) + 2,
                install_faults=len(new) + 11, remove_faults=len(new) + 11,
                unowned_refused=1, upgrade_restored=len(old), upgraded=len(new),
                missing_gui_precheck=2, repaired=len(new), remove_restored=len(new),
                removed=len(new), reinstalled=len(new), preserved_sentinels=3)


def rehearse(work, output, receipt, expected):
    env = {**os.environ, "QING_ZIP_ISOLATED": "1", "QING_DEPLOY_REHEARSAL": str(work)}
    for key in ("TEMP", "TMP", "TMPDIR", "APPDATA", "LOCALAPPDATA"):
        env[key] = str(work)
    args = ["cargo", "test", "--manifest-path", DEPLOY / "Cargo.toml", "--locked", "--offline",
            "--target-dir", DEPLOY / "target", "-j2", "--bin", "qing-deploy",
            "--", "--ignored", "--exact", TEST, "--test-threads=1"]
    log = output / "cargo.log"
    with log.open("xb") as stream:
        result = subprocess.run(args, cwd=ROOT, env=env, stdin=subprocess.DEVNULL,
                                stdout=stream, stderr=subprocess.STDOUT, timeout=300)
    receipt.update(cargo_exit=result.returncode, log_sha256=sha(log))
    result.check_returncode()
    # A typo in the test filter can otherwise look like a passing run.
    checks = {}
    for line in (work / "checks.txt").read_text("ascii").splitlines():
        name, value = line.split("=", 1)
        require(name not in checks, f"Duplicate rehearsal check: {name}")
        checks[name] = int(value)
    receipt["checks"] = checks
    require(checks == expected, "Rehearsal did not cover the reviewed checks")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True, help="Directory with build.json")
    parser.add_argument("--sha256", required=True, help="Independently pinned SHA-256 of build.json")
    parser.add_argument("--legacy-dist", required=True, type=Path, help="Official 0.18.0 x64 files")
    parser.add_argument("--out", required=True, type=Path, help="New evidence directory")
    parser.add_argument("--allow-older-inputs", action="store_true",
                        help="Allow earlier pre-release bytes only for method validation")
    args = parser.parse_args()
    directory = args.candidate.resolve(strict=True)
    baseline = args.legacy_dist.resolve(strict=True)
    output = args.out.resolve()
    require(not output.is_relative_to(directory) and not output.is_relative_to(baseline),
            "Evidence must not change either package directory")
    output.mkdir(exist_ok=False)
    report = dict(status="failed", started_utc=datetime.now(timezone.utc).isoformat(),
                  legacy=dict(version="0.18.0", setup=OLD_SETUP, portable=OLD_PORTABLE),
                  scope="Private ordinary files and memory records. No package execution, "
                        "Windows registration, shortcuts, profile migration or shell actions.",
                  harness_sha256=sha(Path(__file__)),
                  tests_sha256={p.name: sha(p) for p in sorted((DEPLOY / "src").glob("*.rs"))})
    try:
        build = load_candidate(directory, args.sha256.lower(), args.allow_older_inputs, report)
        with tempfile.TemporaryDirectory(prefix="qing-native-upgrade-") as temp:
            work = Path(temp).resolve(strict=True)
            require(Path(temp).absolute() == work, "Redirected rehearsal directory")
            old = extract_legacy(baseline, work / "legacy")
            new = extract_candidate(directory, build, work)
            rehearse(work, output, report, expected_checks(old, new, report))
        require({name: sha(ROOT / name) for name in INPUTS} == report["checked_inputs"]
                and sha(Path(__file__)) == report["harness_sha256"]
                and {p.name: sha(p) for p in (DEPLOY / "src").glob("*.rs")} == report["tests_sha256"],
                "Rehearsal sources changed while checking package bytes")
        report["status"] = "method-only" if report["different_inputs"] else "passed"
    finally:
        report["finished_utc"] = datetime.now(timezone.utc).isoformat()
        with (output / "receipt.json").open("x", encoding="utf-8") as f:
            json.dump(report, f, ensure_ascii=False, indent=2)
    print(report["status"], report["candidate_version"], report["checks"])


if __name__ == "__main__":
    main()
