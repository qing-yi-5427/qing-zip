"""Inputs for the 0.18.0 versus packaged GPUI Release comparison.

This module never launches either program or follows executable paths in logs.
The caller supplies the trusted portable tree and the expected build.json digest.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import shutil

import benchmark
from classic_session import flag
from host import LEGACY, SCRIPTS, digest, require
from metrics import competing_compilers, platform_info
from native_images import CURRENT, LEGACY_IMAGES, native_helpers
from native_pair import IMAGES, ROLES, verify_build
from stage_release import verify_release
from verify import validate_package


ROOT = SCRIPTS.parent
BASE = ROOT / "evidence" / "baseline"
ROUNDS = 10
GUI = {
    "home": None,
    "archive": "4537273861a0e812bccb349cb06612ad50db8802cb2b974eacd1fa19e01c8291",
    "large": "55a5a4d16a15b35fa1880cc27e115dd3979887b4f48ed295ba76027a04b4512c",
    "quick": "840eb38b58fc7a70296c216fabb63720838bbdc15f0368ddb6a2b6475058e82b",
}
CASES = (*GUI, "cli")
# Sorted JSON of the four CLI corpus receipts in AB7. Includes manifest and
# archive digests, input counts, uncompressed bytes and compressed lengths.
CLI_DIGEST = "8143459ccd6fc2886be77567ecf04b50a41258112d8222316ad92669b38da42e"
MODULES = (
    "benchmark", "host", "inputs", "metrics", "throughput", "stage_release", "inventory",
    "verify", "sensitivity", "paired_ui", "native_pair", "cli_launch", "native_images", "classic_inputs",
    "classic_compare", "classic_diagnostics", "legacy_ui", "native_access", "scenes",
    "transition", "audit_pair", "classic_session",
)


def corpus_digest(corpora):
    return hashlib.sha256(json.dumps(corpora, sort_keys=True, allow_nan=False).encode()).hexdigest()


def gui_controls(case):
    require(case in GUI, "Unknown GUI case")
    return dict(rounds=ROUNDS, idle_seconds=3, client_pixels=[1650, 1200], cases=[case],
                home_actions=True, settle_seconds=2, calibration_seconds=5)


def destination(name):
    require(re.fullmatch("[A-Za-z0-9_-]+", name), "Use a single fresh evidence run name")
    return BASE / name


def prepare_host():
    # Only --prepare reads current environment and contention. Replaying a
    # receipt offline does not need the original displays or a quiet session.
    temporary = {Path(os.environ[k]).resolve(strict=True) for k in ("TEMP", "TMP", "TMPDIR")}
    require(len(temporary) == 1, "Use a single dedicated temporary directory")
    temp, = temporary
    require(temp.parent == BASE.parent and temp.name.startswith("local-") and temp.is_dir(),
            "Expected a dedicated evidence/local-* temporary directory")
    require(shutil.disk_usage(temp).free >= 2 * 1024**3, "Insufficient scratch space")
    require(not competing_compilers(), "Wait for concurrent compilers to finish")
    LEGACY["guard"](["0.18.0"])
    require(not any(name in (LEGACY_IMAGES.cli, LEGACY_IMAGES.worker, CURRENT.cli, CURRENT.worker)
                    for _, name in LEGACY["BROWSE"]["process_entries"]().values()),
            "A CLI or worker is already active")
    # Win32 returns the monitor bounds as tuples. Compare in JSON form.
    platform = json.loads(json.dumps(platform_info()))
    primary(platform)
    return dict(platform=platform, temporary_root=str(temp), session_flag=flag())


def primary(platform):
    displays = [d for d in platform["displays"] if d["Flags"] & 1]
    require(len(displays) == 1 and displays[0]["hz"] == 160 and
            displays[0]["physical"] == [3840, 2160] and displays[0]["rotation"] == 0,
            "Review the reference display calibration")
    return displays[0]["Device"]


def sources():
    names = [*benchmark.PARENT_SCRIPTS, *(module + ".py" for module in MODULES)]
    current = benchmark.measurement_sources()
    return dict(scripts={name: current[name] for name in names},
                observer=digest(SCRIPTS / "native-bench" / "observe_compilers.ps1"),
                payload=digest(SCRIPTS / "native-payload.txt"))


def check_builds(candidate, pin):
    require(re.fullmatch("[0-9a-f]{64}", pin), "Supply a trusted build.json SHA-256")
    exe = candidate.resolve(strict=True)
    require(exe.name == IMAGES[0] and exe.parent.name.endswith("-portable") and
            exe.parent.parent.parent == ROOT / "dist", "Use the local portable GUI")
    manifest = exe.parent.parent / "build.json"
    encoded = manifest.read_bytes()
    require(hashlib.sha256(encoded).hexdigest() == pin, "Unexpected candidate build.json")
    record = json.loads(encoded)
    reference = verify_release(BASE)
    require(reference["commit"] == benchmark.REFERENCE, "Unexpected baseline revision")
    payload = set((SCRIPTS / "native-payload.txt").read_text(encoding="utf-8").splitlines())
    helpers = native_helpers(pin)
    require({p.relative_to(exe.parent).as_posix() for p in exe.parent.rglob("*")
             if p.is_file()} == set(record["files"]) == helpers.payload(payload), "Unexpected portable layout")
    builds = {"gui": {}, "cli": {}}
    for role, folder, receipt in zip(ROLES, (BASE / "release", exe.parent), (reference, record)):
        layout = LEGACY_IMAGES if role == "baseline" else helpers
        for kind, name in (("gui", IMAGES[0]), ("cli", layout.cli)):
            build = benchmark.binding(folder / name, gui=kind == "gui")
            validate_package(build, receipt, name)
            builds[kind][role] = build
    native = builds["gui"]["candidate"]
    runtime, _ = verify_build(record, dict(native, commit=record["start_commit"], build_json_sha256=pin), payload)
    for name in record["files"].keys() - native["package"].keys():
        require(digest(exe.parent / name) == record["files"][name], "Payload changed " + name)
    expected_runtime = LEGACY_IMAGES.runtime(reference["files"])
    require(runtime == expected_runtime and runtime, "Release engine/runtime bytes differ")
    return dict(builds=builds, baseline_commit=reference["commit"],
                baseline_archive_sha256=reference["sha256"],
                baseline_manifest_sha256=digest(BASE / "release.json"),
                candidate_commit=record["start_commit"], candidate_manifest_sha256=pin,
                runtime_files=len(runtime))


def check_receipt(data, case, plan):
    kind = "cli" if case == "cli" else "gui"
    require(tuple(data["builds"]) == ROLES and data["builds"] == plan["packages"]["builds"][kind],
            "Missing, reversed or unaudited executable bindings")
    require(data["platform"] == plan["host"]["platform"], "Platform changed after preflight")
    tracked = plan["sources"]["scripts"]
    require(all(data["scripts"].get(k) == v for k, v in tracked.items()),
            "A measurement or verification script changed")
    if kind == "cli":
        require(data["rounds"] == ROUNDS and corpus_digest(data["corpora"]) == CLI_DIGEST,
                "CLI rounds or corpus differ from reference")
    else:
        require(data["controls"] == gui_controls(case) and
                all(r["archive_sha256"] == GUI[case] for r in data["trials"]),
                "GUI controls or input differ from reference")
