"""Diagnose quick-extract phases on verified private processes, outside timed A/B runs."""
from __future__ import annotations

import argparse
import ctypes as c
from ctypes import wintypes as w
from datetime import datetime, timezone
import json
from pathlib import Path
import shutil
import time
import zipfile

from benchmark import binding, check_quick, fixture
from host import digest, ms, private_app, require, temporary_data
from metrics import cli_metrics, competing_compilers, distribution, kernel, platform_info
from native_images import LEGACY_IMAGES, native_helpers
from paired_ui import build_binding


def identity(app, pid):
    handle = kernel.OpenProcess(0x1000, False, pid)
    if not handle:
        return None
    try:
        owned = w.BOOL()
        if not kernel.IsProcessInJob(handle, int(app.job), c.byref(owned)) or not owned.value:
            return None
        return cli_metrics["process_identity"](kernel, handle)
    finally:
        kernel.CloseHandle(handle)


def observe(app, archive, row, expected, helpers):
    root = identity(app, app.pid)
    require(root and root[1] == app.exe, "Unexpected process identity")
    worker = app.exe.parent / helpers.worker
    target = archive.with_suffix("")
    processes = row["members"] = {}
    marks = row["observed_ms"] = {}
    stamps = []
    while ms(app.start) < 40000:
        stamps.append(ms(app.start))
        if "visible_window" not in marks and app.windows():
            marks["visible_window"] = ms(app.start)
        for pid in app.pids():
            if pid in processes:
                continue
            found = identity(app, pid)
            if not found:
                continue
            birth = round((found[0] - root[0]) / 10000, 3)
            processes[pid] = dict(name=found[1].name, observed_ms=ms(app.start),
                                  created_since_root_ms=birth)
            if found[1] == worker and "worker" not in marks:
                marks["worker"] = processes[pid]["observed_ms"]
                row["worker_created_since_root_ms"] = birth
        if target.is_dir():
            marks.setdefault("output_directory", ms(app.start))
            actual = {p.name for p in target.iterdir()}
            if actual & expected:
                marks.setdefault("first_file", ms(app.start))
            if expected == actual:
                marks["all_files"] = ms(app.start)
                break
        if not app.alive():
            require(target.is_dir() and {p.name for p in target.iterdir()} == expected,
                    "Quick process exited before publication")
            marks["all_files"] = ms(app.start)
            break
        time.sleep(.005)
    else:
        raise TimeoutError("No complete output")
    row["poll_gap_ms"] = distribution([b-a for a, b in zip(stamps, stamps[1:])])
    check_quick(archive, app, row, expected)
    time.sleep(.5)
    if "visible_window" not in marks and app.windows():
        row["window_only_observed_after_grace"] = True


def run(build, source, root, row, helpers):
    work = root / f"{row['role']}-{row['rep']}"
    work.mkdir()
    archive = work / source.name
    shutil.copyfile(source, archive)
    row["archive_sha256"] = digest(source)
    with zipfile.ZipFile(source) as zf:
        expected = set(zf.namelist())
    with private_app(build, ["--quick-extract-keep", archive], work / "profile", row,
                     accept_exit=True) as app:
        observe(app, archive, row, expected, helpers)
    require(digest(archive) == row["archive_sha256"], "Input changed")
    target = archive.with_suffix("")
    with zipfile.ZipFile(source) as zf:
        require({p.name for p in target.iterdir()} == expected and
                all((target / name).read_bytes() == zf.read(name) for name in expected),
                "Changed results after process exit")
    row["verified_after_exit"] = True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("Expected a positive round count")
    data = dict(complete=False, started=datetime.now(timezone.utc).isoformat(),
                platform=platform_info(), rounds=args.rounds, trials=[],
                scripts={p.name: digest(p) for p in Path(__file__).parent.glob("*.py")},
                scope="Diagnostic only. Fresh profiles. Job membership and file polling add "
                      "overhead. Clock for worker birth is Windows FILETIME relative to the "
                      "root. Other times start before CreateProcess and end at first observation.")
    builds = data["builds"] = dict(candidate=build_binding(args.candidate, False))
    if args.baseline:
        builds["baseline"] = binding(args.baseline)
        LEGACY_IMAGES.check(builds["baseline"]["package"])
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    try:
        with temporary_data() as root:
            source = fixture(root, "quick")
            for rep in range(1, args.rounds + 1):
                for role in (list(builds) if rep % 2 else list(reversed(builds))):
                    row = dict(rep=rep, role=role, compilers_at_start=competing_compilers())
                    data["trials"].append(row)
                    helpers = (LEGACY_IMAGES if role == "baseline" else
                               native_helpers(builds[role]["build_json_sha256"]))
                    run(getattr(args, role), source, root, row, helpers)
                    require(row["archive_sha256"] == data["trials"][0]["archive_sha256"],
                            "Fixture changed during the run")
                    print(rep, role, row.get("worker_created_since_root_ms"),
                          row["observed_ms"], flush=True)
        for role, build in builds.items():
            image = getattr(args, role)
            require(build == (build_binding(image, False) if role == "candidate" else binding(image)),
                    "Changed package during observation")
        data["complete"] = True
    except Exception as error:
        data["error"] = repr(error)
        raise
    finally:
        (out / "trace.json").write_text(json.dumps(data, indent=2, ensure_ascii=False),
                                         encoding="utf-8")


if __name__ == "__main__":
    main()
