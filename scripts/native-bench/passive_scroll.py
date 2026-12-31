"""Native only. Default is a private desktop. Never grab pixels or send global input."""
from __future__ import annotations

import argparse
import hashlib
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import shutil
import sys
import time

import win32process

from benchmark import PARENT_SCRIPTS, fixture
from display_path import current_mode
from dxgi_trace import events, tracing
from host import SCRIPTS, digest, private_app, require, temporary_data
from inputs import WindowInput
from metrics import distribution, validate_tree
from owned_gpu import counters, reference
from paired_ui import build_binding
from passive import PASSIVE_ENV, check_window, initial, scrolled
from passive_checks import validate_private, validate_visible
from presents import analyze, scroll
from visible_host import MIN_IDLE_MS, QuietSession, bounded_window

sys.path.insert(0, str(SCRIPTS))
from native_build import BANNED_DLLS, IMAGES, ROOT
from slim_resources import stage_x64_runtime
from x64_runtime import x64_runtime_files


def build(candidate, debug):
    path = candidate.resolve(strict=True)
    require(path.name == "qing-zip.exe" and not (path.parent / "qing_zip_app.dll").exists(),
            "This check is native-only")
    if debug:
        require(path in (ROOT / "target/debug/qing-zip.exe", ROOT / "native/target/debug/qing-zip.exe"),
                "Expected local debug output")
        return dict(debug=True, package={name: digest(path.parent / name) for name in IMAGES})
    require(path.is_relative_to(ROOT / "dist"), "Use a local, audited release output")
    require(b"QING_ZIP_BENCH_NOACTIVATE" in path.read_bytes(),
            "This executable predates the passive window guard")
    return build_binding(path, False)


def prepare(root, candidate, receipt, debug):
    stage = root / "portable"
    stage.mkdir()
    if debug:
        stage_x64_runtime(ROOT / "runtime", stage, x64_runtime_files(ROOT))
    for relative, expected in receipt["package"].items():
        source = candidate.parent / relative
        dest = stage / relative
        require(not Path(relative).is_absolute() and ".." not in Path(relative).parts and
                source.resolve(strict=True) == source, "Unexpected package member")
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, dest)
        require(digest(dest) == expected, "Image changed during copy")
    return stage / "qing-zip.exe"


def modules(app, hwnd):
    """Inventory the verified GUI process only. Do not retain third-party paths."""
    app.check(hwnd)
    windows = Path(os.environ["SystemRoot"])
    package = app.exe.parent
    dlls = [Path(win32process.GetModuleFileNameEx(app.process, module))
            for module in win32process.EnumProcessModulesEx(app.process, 3)]
    app.check(hwnd)
    own = sorted(p.relative_to(package).as_posix() for p in dlls if p.is_relative_to(package))
    system = sorted(p.name for p in dlls if p.is_relative_to(windows))
    require(own == ["qing-zip.exe"] and not BANNED_DLLS.intersection(p.name.lower() for p in dlls),
            "Unexpected packaged module or legacy host in GUI")
    return dict(package=own, os=system, other_count=len(dlls)-len(own)-len(system))


def sample(app, row, gpu, expected):
    hwnd = app.hwnd(timeout=4)
    row["before"] = check_window(app, hwnd)
    ui = initial(app, hwnd)
    time.sleep(.15)
    geometry = app.info(hwnd)
    row["window"] = geometry
    row["mode"] = timing = current_mode(geometry["monitor"])
    if expected:
        require(expected["mode"] == timing and expected["window"]["client"] == list(geometry["client"])
                and all(expected["window"][key] == geometry[key]
                        for key in ("dpi", "monitor", "hz", "window_class")),
                "Display or native client changed since the private preflight")
    row["loaded"] = modules(app, hwnd)
    require(not row["loaded"]["other_count"], "Unexpected non-system module in native GUI")
    require(app.pids() == [app.pid], "Wait for archive workers to finish before a visible probe")
    ctrl = WindowInput(app, hwnd)
    count = round(timing["hz"] * 1.5)
    before = app.accounting()
    require(before["ActiveProcesses"] == 1, "Unexpected Job before sampling")
    trace = row["trace"] = dict(job_total_before=before["TotalProcesses"])
    with tracing(app, hwnd, trace) as path:
        require(trace["pids"] == [app.pid], "Unexpected PID during native probe")
        time.sleep(.08)
        row["ready"] = check_window(app, hwnd)
        with counters(app, gpu, timing, row.setdefault("gpu", {})):
            begin, end, stamps = scroll(ctrl, timing["hz"], count)
        time.sleep(.15)
    after = app.accounting()
    trace["job_total_after"] = after["TotalProcesses"]
    require(before["TotalProcesses"] == after["TotalProcesses"] and after["ActiveProcesses"] == 1
            and app.pids() == [app.pid], "Transient or additional Job member during scroll")
    row["first_after"] = scrolled(ui)
    row["after"] = check_window(app, hwnd)
    require(current_mode(geometry["monitor"]) == timing, "Display timing changed during sample")
    row.update(wheel_ms=stamps, wheel_interval_ms=distribution(b-a for a, b in zip(stamps, stamps[1:])))
    return path, begin, end


def reviewed_gpu(path, manifest):
    """Check the prior idle Job and bind GPU engine names to this native Release."""
    require(path is not None, "Use an independently reviewed large archive GPU reference")
    path = path.resolve(strict=True)
    require(path.is_relative_to(ROOT / "evidence") and path.name == "run.json",
            "Expected a local GPU reference")
    raw = path.read_bytes()
    data = json.loads(raw)
    descriptor = reference(path)
    require(hashlib.sha256(raw).hexdigest() == descriptor["source_sha256"] and
            data["complete"] is True and "error" not in data and
            data["controls"]["cases"] == ["large"] and
            all(data["builds"]["candidate"][k] == manifest[k] for k in ("sha256", "package")),
            "GPU reference differs from the Release")
    rows = [r for r in data["trials"] if r["build"] == "candidate"]
    require(rows and all(r["case"] == "large" and r["exit"] == 0 and not r.get("forced_cleanup")
            and not r["children_after_grace"] and r["idle"]["stable_processes"]
            and "unavailable" not in r["idle"]["gpu"] and r["archive_sha256"] == rows[0]["archive_sha256"]
            for r in rows), "GPU reference lacks a stable large archive Job")
    for row in rows:
        validate_tree(row)
    return descriptor, rows[0]["archive_sha256"]


def require_current(prior, build_record, reference_path):
    gpu, archive = reviewed_gpu(reference_path, build_record)
    data = dict(build=build_record, scripts=sources(), gpu_reference=gpu,
                archive_sha256=archive, debug=False)
    row = validate_private(prior, data)
    require(not BANNED_DLLS.intersection(n.lower() for n in row["loaded"]["os"]),
            "Legacy module in private Release")
    return row


def sources():
    direct = {name: digest(Path(__file__).with_name(name)) for name in (
        "passive_scroll.py", "visible_host.py", "passive.py", "display_path.py", "owned_gpu.py",
        "host.py", "benchmark.py", "metrics.py", "inputs.py", "native_access.py", "dxgi_trace.py",
        "presents.py", "paired_ui.py", "passive_checks.py", "audit_present.py", "verify.py",
        "scenes.py", "transition.py")}
    return {**direct, **{name: digest(SCRIPTS / name) for name in (*PARENT_SCRIPTS,
                        "native_build.py", "slim_resources.py", "x64_runtime.py")}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--gpu-reference", type=Path, help="Prior candidate idle run.json from this host")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--debug-copy", action="store_true", help="Private desktop only")
    mode.add_argument("--approved-visible", type=Path, metavar="PRIVATE_RECEIPT",
                      help="Only after separate review of the matching Release preflight")
    args = parser.parse_args()
    visible = args.approved_visible is not None
    output = args.out.resolve()
    require(output.is_relative_to(ROOT / "evidence") and not output.exists(),
            "Choose an unused local evidence directory")
    candidate = args.candidate.resolve(strict=True)
    manifest = build(candidate, args.debug_copy)
    gpu = reference(args.gpu_reference) if args.gpu_reference else None
    data = dict(mode_name="visible" if visible else "private", debug=args.debug_copy,
                complete=False, build=manifest, scripts=sources(), gpu_reference=gpu,
                started=datetime.now(timezone.utc).isoformat(), observation={},
                scope="Disabled native HWND, owned wheel messages, Job-only DXGI submission "
                      "timings. No pixels, global input, DWM or physical frame observations.")
    output.mkdir(parents=True, exist_ok=False)
    row = data["observation"]
    try:
        expected = None
        if visible:
            receipt = args.approved_visible.resolve(strict=True)
            require(receipt.is_relative_to(ROOT / "evidence") and receipt.name == "passive.json",
                    "Expected a local passive preflight receipt")
            raw = receipt.read_bytes()
            preflight = json.loads(raw)
            expected = require_current(preflight, manifest, args.gpu_reference)
            require(preflight["scripts"] == data["scripts"] and preflight["gpu_reference"] == gpu,
                    "Measurement inputs changed during validation")
            data["preflight_sha256"] = hashlib.sha256(raw).hexdigest()
            row["supervisor"] = dict(min_idle_ms=MIN_IDLE_MS)
            # Fail immediately on activity, without preparing an archive.
            quiet = QuietSession()
        with temporary_data() as root:
            exe = prepare(root, candidate, manifest, args.debug_copy)
            archive = fixture(root, "large")
            data["archive_sha256"] = digest(archive)
            profile = root / "profile"
            if visible:
                require(preflight["archive_sha256"] == data["archive_sha256"], "Different fixture")
                quiet.check()
                host = bounded_window(exe, archive, profile, row, quiet)
            else:
                host = private_app(exe, [archive], profile, row, extra_env=PASSIVE_ENV)
            with host as app:
                path, begin, end = sample(app, row, gpu, expected)
            stream = events(path, row["trace"]["pids"])
            row.update(analyze(stream, begin, end, row["mode"]["hz"]))
            row["accepted"] = any(s["result"] == "success" and len(s["samples"]) >= 10
                                  for s in row["streams"])
            require(row["accepted"] or not visible and any(
                s["result"] == "occluded" and len(s["samples"]) >= 10 for s in row["streams"]),
                "No accepted DXGI stream")
            require(data["archive_sha256"] == digest(archive), "Fixture changed")
        data["complete"] = True
        if visible:
            data["finished"] = datetime.now(timezone.utc).isoformat()
            # Recheck the serialized form including JSON string PID keys.
            validate_visible(preflight, data["preflight_sha256"], json.loads(json.dumps(data)))
    except BaseException as exc:
        data["complete"] = False
        data["error"] = repr(exc)
        raise
    finally:
        data["finished"] = datetime.now(timezone.utc).isoformat()
        (output / "passive.json").write_text(json.dumps(data, indent=2, ensure_ascii=False),
                                               encoding="utf-8")
    print(data["mode_name"], "first row after scroll", row["first_after"],
          "accepted", row["accepted"], "confirmed stopped", row["trace"]["confirmed_stopped"])


if __name__ == "__main__":
    main()
