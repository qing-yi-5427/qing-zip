"""Pinned portable packages and paired private-desktop trial receipts.

Accept two trusted local native x64 packages only. The offline verifier reads
fixed relative evidence paths, never executable paths supplied in a receipt.
"""
from __future__ import annotations

from datetime import datetime, timezone
import json
import re

from benchmark import PARENT_SCRIPTS
from host import SCRIPTS, digest, require
from metrics import distribution
from native_images import CURRENT, native_helpers
from paired_ui import build_binding
from sensitivity import compiler_windows, impact, instant


ROLES = ("baseline", "candidate")
IMAGES = CURRENT.images
TARGET = "x86_64-pc-windows-msvc"
PREFERENCES = dict(theme="light", sameFolder=True, reduceMotion=True, overwrite="error",
                   deepExtract=False, openAfter=False, closeAfter=False)
COMMON = ("native_images", "native_pair", "pair_audit", "pair_run", "pair_probe", "benchmark", "host", "inputs", "metrics",
          "native_access", "paired_ui", "scenes", "transition", "workbench",
          "workbench_record", "creation_controls", "sensitivity", "verify", "throughput",
          "inventory", "stage_release", "legacy_ui")


def now():
    return datetime.now(timezone.utc).isoformat()


def save(path, value):
    with path.open("x", encoding="utf-8") as out:
        json.dump(value, out, ensure_ascii=False, indent=2, allow_nan=False)
    return digest(path)


def check_json(path, value, sha):
    # pywin32 returns RECT as a tuple on some builds. Compare its serialized
    # representation, including the same line endings used by save().
    encoded = json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False)
    require(digest(path) == sha and path.read_text(encoding="utf-8") == encoded,
            "Checkpoint differs from receipt: " + path.name)


def sources(extra):
    names = [*PARENT_SCRIPTS, "native-payload.txt", "native-bench/observe_compilers.ps1"]
    names += ["native-bench/" + name + ".py" for name in (*COMMON, *extra)]
    return {name: digest(SCRIPTS / name) for name in names}


def bind(paths, output=None):
    builds = {}
    for role in ROLES:
        exe = paths[role].resolve(strict=True)
        require(exe.name == IMAGES[0], "Expected native GUI executable")
        build = build_binding(exe, False)
        manifest = exe.parent.parent / "build.json"
        record = json.loads(manifest.read_bytes())
        require({p.relative_to(exe.parent).as_posix() for p in exe.parent.rglob("*")
                 if p.is_file()} == set(record["files"]), "Unexpected portable layout")
        for name in record["files"].keys() - build["package"].keys():
            require(digest(exe.parent / name) == record["files"][name],
                    "Changed portable payload " + name)
        build["commit"] = record["start_commit"]
        builds[role] = build
        if output is not None:
            with (output / (role + "-build.json")).open("xb") as out:
                out.write(manifest.read_bytes())
    return builds


def verify_build(record, build, payload):
    helpers = native_helpers(build["build_json_sha256"])
    images = helpers.images
    commit = record["start_commit"]
    proof = record["provenance"]
    files = record["files"]
    require(record["target"] == proof["target"] == TARGET and
            record["dirty"] is False and record["reused_existing_binaries"] is False and
            re.fullmatch("[0-9a-f]{40}", commit) and commit == record["end_commit"] == build["commit"]
            and instant(record["started_utc"]) < instant(record["completed_utc"]),
            "Unconfirmed x64 Release source")
    helpers.check(files)
    require(set(files) == helpers.payload(payload) and all(re.fullmatch("[0-9a-f]{64}", v) for v in files.values())
            and proof["schema"] == 2 and proof["rustflags"] == record["rustflags"]
            and proof["images"] == {k: files[k] for k in images}, "Incomplete PE provenance")
    binaries = {k: v for k, v in files.items() if k.startswith("runtime/") or k in images}
    require(build["package"] == binaries and build["sha256"] == binaries[IMAGES[0]],
            "Runtime or GUI does not match the portable manifest")
    return helpers.runtime(binaries), record["rustflags"]


def packages(folder, builds, pins=None):
    payload = set((SCRIPTS / "native-payload.txt").read_text(encoding="utf-8").splitlines())
    require(tuple(builds) == ROLES and all(len({b[k] for b in builds.values()}) == 2
            for k in ("sha256", "commit", "build_json_sha256")), "Expected two distinct Releases")
    checks = []
    for i, (role, build) in enumerate(builds.items()):
        manifest = folder / (role + "-build.json")
        sha = digest(manifest)
        require(sha == build["build_json_sha256"] and (pins is None or sha == pins[i]),
                "Unexpected packaging receipt for " + role)
        checks.append(verify_build(json.loads(manifest.read_bytes()), build, payload))
    require(checks[0] == checks[1], "Different native runtimes or Rust security options")


def plan(rounds):
    require(type(rounds) is int and 1 <= rounds <= 100 and (rounds == 1 or not rounds % 2),
            "Use one diagnostic pair or an even number of measured pairs up to 100")
    for i in range(rounds + 1):
        for role in ROLES if i % 2 else reversed(ROLES):
            yield i, role


def pairs(report):
    rows = report["trials"]
    require(list(plan(report["rounds"])) == [(r["round"], r["role"]) for r in rows]
            and all(type(r["round"]) is int for r in rows), "Incomplete or duplicate paired trials")
    return [rows[i:i+2] for i in range(0, len(rows), 2)]


def measurements(measured, get):
    """Keep the pairing, treating candidate minus baseline as the signed delta."""
    by_role = {role: [] for role in ROLES}
    by_first = {role: [] for role in ROLES}
    deltas = []
    for pair in measured:
        values = {r["role"]: get(r) for r in pair}
        for role in ROLES:
            by_role[role].append(values[role])
        difference = values["candidate"] - values["baseline"]
        deltas.append(difference)
        by_first[pair[0]["role"]].append(difference)
    return dict(**{role: distribution(x) for role, x in by_role.items()}, deltas=deltas,
                difference=distribution(deltas), lower=sum(d < 0 for d in deltas),
                equal=deltas.count(0), higher=sum(d > 0 for d in deltas),
                difference_by_first={role: distribution(x) for role, x in by_first.items()})


def compiler_report(report, log, strict):
    groups = pairs(report)
    observed = compiler_windows(log) if log else None
    diagnostics = []
    for group in groups:
        runs = [dict(started_utc=r["started_utc"], ended_utc=r["ended_utc"],
                     compilers_at_start=r["compilersBefore"], compilers=r["compilersAfter"])
                for r in group]
        if observed:
            result = impact("paired", runs, observed)
        else:
            names = {name for r in runs for name in r["compilers_at_start"] + r["compilers"]}
            result = dict(fully_watched=False, compiler_names=sorted(names), compiler_pids=[])
        diagnostics.append(dict(round=group[0]["round"], **result))
    valid = (report["rounds"] > 1 and all(d["fully_watched"] and
             not (d["compiler_names"] or d["compiler_pids"]) for d in diagnostics))
    result = dict(strict_eligible=valid, log_sha256=digest(log) if log else None, pairs=diagnostics)
    print(json.dumps(result, ensure_ascii=False))
    require(not strict or valid, "Unbalanced, unwatched or compiler-affected pair")
    return result
