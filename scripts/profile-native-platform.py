"""Build a throwaway instrumented GPUI dependency for the actual qing-zip binary.

Use an isolated local worktree on Windows. Do not redistribute the resulting
executable. No code in the shipping build calls these diagnostic functions.
"""
import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

import native_build as build
import native_gpui as gp
from diagnostics import listing_probe

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
TRACE = HERE / "diagnostics" / "platform_timing.rs"
EXPECTED_TREE = "ade4e04ce59681a5b30b86a6cede9b6e4b026024d2016f8def00a283e7a03348"

# Insert BEFORE these statements, only in the exact verified source tree.
# A new dependency or patch needs the positions reviewed again.
STEPS = {
    "app.rs": {
        136: "app_start",
        601: "platform_ready",
        610: "keyboard_start",
        613: "keyboard_ready",
        693: "app_ready",
        951: "window_start",
        954: "build_view",
        963: "first_draw",
        964: "initial_draw_ready",
    },
    "platform/windows/platform.rs": {
        92: "windows_start",
        95: "ole_ready",
        96: "dx_ready",
        103: "text_start",
        107: "text_ready",
        131: "message_hwnd",
        138: "dispatcher_ready",
        143: "drag_begin",
        147: "drag_ready",
        150: "platform_configured",
        318: "@flush",
        413: "win32_start",
        414: "win32_ready",
    },
    "platform/windows/directx_devices.rs": {
        54: "factory_start",
        58: "factory_ready",
        107: "adapter_ready",
        159: "device_start",
        177: "device_ready",
    },
    "platform/windows/direct_write.rs": {
        80: "dwrite_factory",
        88: "dwrite_loaders",
        188: "system_fonts_start",
        201: "system_fonts_ready",
        207: "custom_fonts_ready",
    },
    "platform/windows/window.rs": {
        107: "renderer_start",
        109: "renderer_ready",
        438: "hwnd_start",
        458: "hwnd_ready",
        461: "drop_registered",
    },
    "platform/windows/directx_renderer.rs": {
        140: "resources_begin",
        142: "resources_ready",
        144: "globals_ready",
        147: "pipelines_ready",
        158: "composition_ready",
        205: "present_begin",
        206: "present_return",
        287: "gpu_draw",
        288: "pre_draw_ready",
    },
    "window.rs": {
        1925: "roots_start",
        1926: "roots_ready",
        2037: "prepaint_start",
        2042: "prepaint_ready",
    },
}


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def diagnostic_override(directory):
    meta = gp.verify()
    check(meta["tree_sha256"] == EXPECTED_TREE, "Review GPUI timing positions")
    copy = directory / gp.NAME
    shutil.copytree(gp.SOURCE, copy)
    config = directory / gp.CONFIG.name
    config.write_bytes(gp.config_bytes(directory))
    source = copy / "src"
    tracker = source / "qing_platform_trace.rs"
    with tracker.open("xb") as out:
        out.write(TRACE.read_bytes())
    with (source / "gpui.rs").open("ab") as out:
        out.write(b"\nmod qing_platform_trace;\n")
    for name, insert in STEPS.items():
        path = source / name
        lines = path.read_text(encoding="utf8").splitlines(keepends=True)
        for number, key in sorted(insert.items(), reverse=True):
            index = number - 1
            check(0 <= index < len(lines), "Invalid GPUI timing position")
            operation = "finish()" if key == "@flush" else f'mark("{key}")'
            lines.insert(index, f"        crate::qing_platform_trace::{operation};\n")
        path.write_text("".join(lines), encoding="utf8", newline="\n")
    return config, {name: build.sha(source / name)
                    for name in (*STEPS, "gpui.rs", tracker.name)}


def frozen():
    status = subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT)
    check(not status, "Commit changes before capturing an attribution build")
    return subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT).decode().strip()


def describe(exe):
    paths = [exe.parent / item for item in build.IMAGES]
    paths.extend(p for p in (exe.parent / "runtime").rglob("*") if p.is_file())
    return {p.relative_to(exe.parent).as_posix(): build.sha(p) for p in sorted(paths)}


def compile_probe(base, listing):
    head = frozen()
    build.check_hardening()
    base.mkdir(exist_ok=False)
    # The only edited GPUI files are untracked copies under this fresh folder.
    with tempfile.TemporaryDirectory(dir=base, prefix="timing-") as folder:
        config, modified = diagnostic_override(Path(folder))
        commands = build.build_commands()
        application, detail = (listing_probe.snapshot(ROOT, head, Path(folder), build.sha)
                               if listing else (ROOT, {}))
        with (base / "compile.log").open("xb") as log:
            for command in commands:
                original = gp.CONFIG.relative_to(ROOT).as_posix()
                if original in command:
                    command[command.index(original)] = config.relative_to(ROOT).as_posix()
                if listing:
                    i = command.index("--manifest-path") + 1
                    command[i] = (application / command[i]).relative_to(ROOT).as_posix()
                command.extend(["--offline", "-j", "3"])
                subprocess.run(command, cwd=ROOT, stdout=log, stderr=log, check=True)
        gpui_source = json.dumps(str(config.parent / gp.NAME))[1:-1].encode("ascii")
        with (base / "compile.log").open("rb") as log:
            check(any(gpui_source in line for line in log),
                  "Cargo did not report the instrumented GPUI source")
        check(head == frozen(), "Source changed during compilation")
    target = base / "diagnostic"
    target.mkdir()
    for name in build.IMAGES:
        shutil.copyfile(build.BIN / name, target / name)
    shutil.copytree(ROOT / "runtime", target / "runtime")
    manifest = base / "probe.json"
    data = dict(commit=head, dependency=EXPECTED_TREE, modified=modified,
                files=describe(target / build.IMAGES[0]), commands=commands,
                driver=build.sha(Path(__file__)), tracker=build.sha(TRACE))
    if listing:
        data.update(listing=detail, listing_driver=build.sha(Path(listing_probe.__file__)))
    with manifest.open("x", encoding="utf8") as out:
        json.dump(data, out, indent=2)
    print("Diagnostic manifest SHA256", build.sha(manifest), flush=True)



def read_trace(path):
    expected = {label for points in STEPS.values() for label in points.values()}
    expected.remove("@flush")
    marks, spans = {}, {}
    previous = 0
    for line in path.read_text(encoding="utf8").splitlines():
        label, raw = line.split("\t")
        check(label in expected and label not in marks, "Unexpected or repeated stage")
        moment = int(raw)
        check(moment >= previous, "Clock moved backwards")
        marks[label] = moment
        spans[label] = (moment - previous) / 1000
        previous = moment
    check(marks.get("app_start") == 0 and "app_ready" in marks and
          "roots_ready" in marks and "initial_draw_ready" in marks,
          "Missing platform, window or initial draw timing")
    return marks, spans


def measure(base, args):
    sys.path.insert(0, str(HERE / "native-bench"))
    import launch_times as launch
    from metrics import distribution, platform_info

    exe = base / "diagnostic" / "qing-zip.exe"
    manifest = base / "probe.json"
    check(build.sha(manifest) == args.pin, "Probe receipt changed")
    proof = json.loads(manifest.read_text(encoding="utf8"))
    check(proof["driver"] == build.sha(Path(__file__)) and proof["tracker"] == build.sha(TRACE),
          "Timing source changed")
    check(describe(exe) == proof["files"], "Probe binaries changed")
    if "listing" in proof:
        check(proof["listing_driver"] == build.sha(Path(listing_probe.__file__)),
              "Listing timing source changed")
    folder = base / args.out
    folder.mkdir(exist_ok=False)
    receipt = folder / "timeline.json"
    rows = []
    report = dict(probe=args.pin, commit=proof["commit"], platform=platform_info(), trials=rows,
                  inputs={}, summary={}, units="milliseconds unless suffixed _us",
                  purpose="diagnostic, instrumented GPUI, private desktop, not a release benchmark")
    for case in args.cases:
        with launch.temporary_data() as root:
            sample = launch.fixture(root, case)
            initial = None if not sample else launch.digest(sample)
            report["inputs"][case] = initial
            order = None
            for i in range(args.rounds):
                profile = root / f"profile-{i}"
                for state in ("fresh", "reused"):
                    row = launch.measure(exe, profile, sample)
                    if "listing" in proof:
                        trace = profile / "temp" / f"launch-{row['pid']}.json"
                        probe = dict(json.loads(trace.read_bytes())["listing_probe_us"])
                        if sample:
                            expected = ("read_request", "engine_ready", "listing_taken", "index_ready",
                                        "browser_ready", "ui_received", "tab_ready", "directory_render",
                                        "rows_begin", "ax_before", "ax_after")
                            ticks = [probe[k] for k in expected]
                            check(ticks == sorted(ticks), "Listing timing changed order")
                        row["listing_probe_us"] = probe
                    marks, spans = read_trace(profile / "temp" / f"platform-{row['pid']}.tsv")
                    row.update(case=case, state=state, round=i, platform_us=marks, span_ms=spans)
                    rows.append(row)
                    receipt.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf8")
                    check(not row["observed_compilers"], "Competing compiler observed")
                    # Only compare intervals that had the same neighbours.
                    if order is None:
                        order = list(marks)
                    check(order == list(marks), "Timing order changed, review individual traces")
            check(not sample or launch.digest(sample) == initial, "Input archive changed")
        for state in ("fresh", "reused"):
            subset = [row for row in rows if row["case"] == case and row["state"] == state]
            total = report["summary"][f"{case}-{state}"] = {}
            for end in order:
                total[end] = distribution([row["span_ms"][end] for row in subset])
            top = sorted(order, key=lambda k: total[k]["median"], reverse=True)[:6]
            print(case, state, "intervals ending at", {k: total[k]["median"] for k in top}, flush=True)
    check(describe(exe) == proof["files"] and build.sha(manifest) == args.pin, "Probe changed")
    report["complete"] = True
    receipt.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf8")
    print("Timeline SHA256", build.sha(receipt), flush=True)


def label(arg):
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]{0,36}", arg):
        raise argparse.ArgumentTypeError("Expected a short local run name")
    return arg


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--build", type=label)
    group.add_argument("--measure", type=label)
    parser.add_argument("--pin", help="SHA256 of the diagnostic probe.json")
    parser.add_argument("--listing", action="store_true",
                        help="Also instrument a disposable Git copy of the app and its local crates")
    parser.add_argument("--out", type=label)
    parser.add_argument("--rounds", type=int, default=12)
    parser.add_argument("--cases", nargs="+", choices=("home", "archive", "large"),
                        default=["home", "large"])
    args = parser.parse_args()
    evidence = ROOT / "evidence"
    check(evidence.resolve() == evidence and
          Path(tempfile.gettempdir()).resolve().is_relative_to(evidence),
          "Use a worktree-local TEMP under evidence")
    parent = evidence / "platform-timing"
    base = parent / (args.build or args.measure)
    check(base.resolve() == base, "Unexpected probe path")
    if args.build:
        parent.mkdir(exist_ok=True)
        compile_probe(base, args.listing)
    else:
        check(not args.listing, "--listing is a build option")
        check(args.out and args.pin and args.rounds > 0 and len(set(args.cases)) == len(args.cases),
              "Measurement requires --out, --pin, positive rounds and distinct cases")
        measure(base, args)


if __name__ == "__main__":
    main()
