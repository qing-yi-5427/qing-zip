"""Compare trusted x64 Release packages on private Windows desktops.

Example (from the worktree):
  python scripts/native-bench/benchmark.py --baseline evidence/baseline/release/qing-zip.exe --out evidence/run01
Add --candidate <native portable exe> to run both builds in alternating order.
See docs/native/baseline.md for interpretation, including visual-review limits.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import shutil
import struct
import time
import zipfile

from PIL import ImageChops, ImageStat

from host import SCRIPTS, digest, display_modes, ms, private_app, require, temporary_data
from inputs import WindowInput
from metrics import competing_compilers, distribution, idle, platform_info


MARKER = "A001-交接清单.txt"
SIZES = {"home": 0, "archive": 121, "large": 100000, "quick": 121}
REFERENCE = "e3aa609c779e430669dd184e6134704f172bc8ba"


# These helpers are loaded via runpy outside the local benchmark folder.
PARENT_SCRIPTS = ("compare-slim-desktop.py", "measure-webview-archive.py",
                  "benchmark-archive-browse.py", "archive_process_metrics.py",
                  "benchmark-extract-pairs.py")


def measurement_sources():
    local = Path(__file__).parent.glob("*.py")
    files = [*local, *(SCRIPTS / name for name in PARENT_SCRIPTS)]
    hashes = {p.name: digest(p) for p in files}
    require(len(files) == len(hashes), "Ambiguous benchmark script name")
    return hashes


def fixture(root, case):
    """Same ZIP bytes, member names, clock and file order in every trial."""
    count = SIZES[case]
    if not count:
        return None
    path = root / ("年度档案.zip" if case == "large" else "交接资料.zip")
    with zipfile.ZipFile(path, "x") as archive:
        for index in range(count):
            name = MARKER if not index else f"B{index:06d}-项目记录.txt"
            body = (f"qing-zip fixture {index:06d}\n").encode() * (400 if case == "quick" else 1)
            info = zipfile.ZipInfo(name, date_time=(2025, 8, 18, 9, 30, 0))
            archive.writestr(info, body, compress_type=zipfile.ZIP_DEFLATED, compresslevel=1)
    return path


def binding(exe, *, gui=True):
    path = exe.resolve(strict=True)
    require("debug" not in (part.lower() for part in path.parts), "Do not compare debug builds")
    with path.open("rb") as stream:
        stream.seek(60)
        stream.seek(struct.unpack("<I", stream.read(4))[0])
        require(stream.read(6) == b"PE\0\0\x64\x86", f"Expected x64 image at {path}")
        stream.seek(24 + 68 - 6, 1)
        subsystem = b"\x02\0" if gui else b"\x03\0"
        require(stream.read(2) == subsystem, f"Unexpected PE subsystem at {path}")
    # Pin the whole portable build, not a launcher without its library or workers.
    entries = [p for p in path.parent.iterdir() if p.suffix.lower() in (".dll", ".exe")]
    entries.extend(p for p in (path.parent / "runtime").rglob("*") if p.is_file())
    return dict(path=str(path), sha256=digest(path),
                package={p.relative_to(path.parent).as_posix(): digest(p) for p in sorted(entries)})


def signal_crop(image, home=None):
    """Sample row labels, or the two primary actions on a particular home layout."""
    w, h = image.size
    if home:
        # Both boxes must include the labels for Open and Create. Old WebView
        # has them at the top, the native home has them in the centre.
        rect = {"baseline": (.25, .14, .75, .21),
                "candidate": (.45, .47, .73, .55)}[home]
        return image.crop(tuple(round(a * b) for a, b in zip(rect, (w, h, w, h)))).convert("L")
    return image.crop((round(w * .28), round(h * .31),
                       round(w * .50), round(h * .54))).convert("L")


def visual_difference(image, template, home=None):
    crop = signal_crop(image, home)
    require(crop.size == template.size, "Window geometry changed between samples")
    return ImageStat.Stat(ImageChops.difference(crop, template)).mean[0]


def wait_content(app, hwnd, template, row, home=None):
    samples = row["observations"] = []
    while time.perf_counter() - app.start < 30:
        tick = time.perf_counter()
        image = app.capture(hwnd)
        observed = ms(app.start)
        difference = visual_difference(image, template, home)
        samples.append([observed, ms(tick), round(difference, 4)])
        if difference < 0.7:
            row["matched_ms"] = observed
            row["previous_unmatched_ms"] = samples[-2][0] if len(samples) > 1 else None
            return image
        time.sleep(.012)
    raise TimeoutError("Window content did not match. Review the reference screenshot.")


def check_quick(archive, app, row, expected):
    target = archive.with_suffix("")
    deadline = app.start + 40
    # A worker may briefly publish its last temporary path before the final
    # rename. A matching count says nothing about which names are present.
    near = row["pending_name_samples"] = []
    while time.perf_counter() < deadline:
        actual = set(p.name for p in target.iterdir()) if target.is_dir() else set()
        if actual == expected:
            row["all_paths_observed_ms"] = ms(app.start)
            break
        if len(actual) >= len(expected) and len(near) < 8:
            near.append(dict(ms=ms(app.start), missing=sorted(expected - actual)[:4],
                             extra=sorted(actual - expected)[:4]))
        if not app.alive():
            # A lightweight shell worker can exit between enumeration and
            # the liveness query. Repeat once after exit, then fail closed.
            final = set(p.name for p in target.iterdir()) if target.is_dir() else set()
            require(final == expected, "Quick GUI exited with an incomplete file inventory")
            row["all_paths_observed_ms"] = ms(app.start)
            break
        time.sleep(.005)
    else:
        raise TimeoutError("Expected all quick-extract files in the dedicated output")
    with zipfile.ZipFile(archive) as source:
        require(set(p.name for p in target.iterdir()) == set(source.namelist()) == expected,
                "Unexpected quick-extract file inventory")
        for name in source.namelist():
            require((target / name).read_bytes() == source.read(name),
                    f"Output content mismatch for {name}")
    row.update(verified_files=SIZES["quick"], outputs_verified_ms=ms(app.start))


def trial(exe, case, source, profile, row, out, template, args):
    row["archive_sha256"] = digest(source) if source else None
    if case == "quick":
        with zipfile.ZipFile(source) as archive:
            expected = set(archive.namelist())
            require(len(expected) == len(archive.infolist()) == SIZES["quick"],
                    "Invalid quick fixture")
    row["compilers_at_start"] = competing_compilers()
    argv = ["--quick-extract-keep", source] if case == "quick" else ([source] if source else [])
    row["started_utc"] = datetime.now(timezone.utc).isoformat()
    with private_app(exe, argv, profile, row, accept_exit=case == "quick") as app:
        if case == "quick":
            check_quick(source, app, row, expected)
            # Publication may precede the GUI's completion receipt. A compact
            # shell process can also finish without ever opening a window.
            time.sleep(.5)
            if app.alive() and app.windows() and row["phase"] == "calibration":
                window = app.hwnd()
                row["window"] = app.info(window)
                app.capture(window).save(out)
            row["exited_after_publication"] = not app.alive()
        else:
            window = app.hwnd()
            row["hwnd_ms"] = ms(app.start)
            row["window"] = app.info(window)
            if args.client:
                row["initial_window"] = row["window"]
                WindowInput(app, window).resize(*args.client)
                row["resize_ms"] = ms(app.start)
                row["window"] = app.info(window)
                require(list(row["window"]["client"][2:]) == args.client,
                        "Could not set the requested client size")
            home = row["build"] if case == "home" and args.home_actions else None
            if template is None:
                # Calibration is excluded from timing statistics. The run's
                # screenshots must be visually reviewed before using results.
                time.sleep(args.calibration)
                image = app.capture(window)
                image.save(out)
                template = True
                if case in ("archive", "large") or home:
                    template = signal_crop(image, home)
                    require(ImageStat.Stat(template).stddev[0] > 8,
                            "Blank or low-contrast template. Inspect the capture.")
                    time.sleep(.2)
                    require(visual_difference(app.capture(window), template, home) < .7,
                            "Reference content has not stabilized yet")
            elif case in ("archive", "large") or home:
                image = wait_content(app, window, template, row, home)
                image.save(out)
            elif case == "home":
                time.sleep(args.settle)
                app.capture(window).save(out)
            if case != "home" or home or row["phase"] == "calibration":
                time.sleep(args.settle)
            row["idle"] = idle(app, args.idle)
            names = [m["image"].lower() for m in row["idle"]["after"]["members"]]
            require(("msedgewebview2.exe" in names) == (row["build"] == "baseline"),
                    "Unexpected WebView process membership")
    row["ended_utc"] = datetime.now(timezone.utc).isoformat()
    if out.is_file():
        row["capture_sha256"] = digest(out)
    if source:
        require(digest(source) == row["archive_sha256"], "Source was modified")
    if case == "quick":
        target = source.with_suffix("")
        require(set(p.name for p in target.iterdir()) == expected,
                "Output file inventory changed on exit")
        with zipfile.ZipFile(source) as archive:
            require(all((target / name).read_bytes() == archive.read(name) for name in expected),
                    "Output changed on exit")
        row["verified_after_exit"] = True
    return template


def summary(rows):
    results = {}
    for row in rows:
        if row["phase"] == "calibration" or row.get("exit") != 0:
            continue
        group = results.setdefault(f"{row['case']}/{row['phase']}/{row['build']}", {})
        for key in ("hwnd_ms", "matched_ms", "all_paths_observed_ms",
                    "outputs_verified_ms", "peak_job_commit"):
            if key in row:
                group.setdefault(key, []).append(row[key])
        if "idle" in row:
            idle_row = row["idle"]
            for key in ("member_count", "private_bytes", "private_ws_bytes", "ws_bytes"):
                group.setdefault(key, []).append(idle_row["after"][key])
            group.setdefault("idle_core_percent", []).append(idle_row["core_percent"])
            # PID snapshots cannot account for a transient child between samples.
            if idle_row["stable_processes"] and "max_engine_percent" in idle_row["gpu"]:
                group.setdefault("idle_gpu_busiest_engine_percent", []).append(
                    idle_row["gpu"]["max_engine_percent"])
    return {key: {metric: distribution(v) for metric, v in data.items()}
            for key, data in results.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--cases", nargs="+", choices=SIZES, default=["archive"])
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--idle", type=float, default=3)
    parser.add_argument("--settle", type=float, default=2)
    parser.add_argument("--calibration", type=float, default=5)
    parser.add_argument("--home-actions", action="store_true",
                        help="Time home action labels. Review the layout crops independently.")
    parser.add_argument("--client", type=int, nargs=2, metavar=("WIDTH", "HEIGHT"),
                        help="Normalize workbench client pixels after first HWND. Excludes quick.")
    args = parser.parse_args()
    if args.rounds < 1 or min(args.idle, args.settle, args.calibration) <= 0:
        parser.error("Positive times and rounds are required")
    if args.client and any(n < 100 or n > 16384 for n in args.client):
        parser.error("Client dimensions must be between 100 and 16384 pixels")
    if len(args.cases) != len(set(args.cases)):
        parser.error("Duplicate case")
    if args.home_actions and args.client != [1650, 1200]:
        parser.error("Home action crops require --client 1650 1200")
    builds = {name: exe.resolve(strict=True) for name in ("baseline", "candidate")
              if (exe := getattr(args, name))}
    if not builds:
        parser.error("Supply --baseline, --candidate, or both")
    require(len(set(builds.values())) == len(builds), "Cannot compare a build to itself")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    data = dict(started=datetime.now(timezone.utc).isoformat(),
                reference_commit=REFERENCE, platform=platform_info(), complete=False,
                controls={"rounds": args.rounds, "idle_seconds": args.idle,
                          "client_pixels": args.client, "cases": args.cases,
                          "home_actions": args.home_actions,
                          "settle_seconds": args.settle, "calibration_seconds": args.calibration},
                scripts=measurement_sources(),
                builds={role: binding(path) for role, path in builds.items()}, trials=[],
                scope="Private non-interactive Win32 desktop. First observed HWND, "
                      "PrintWindow list or home action match, or verified output. No cache flush. "
                      "Review calibration/observed PNGs. Not physical presentation timing.")

    def save():
        data["statistics"] = summary(data["trials"])
        (out / "run.json").write_text(json.dumps(data, indent=2, ensure_ascii=False),
                                      encoding="utf-8")

    save()
    try:
        with temporary_data() as root:
            for case in args.cases:
                template = {name: None for name in builds}
                fixtures = root / case
                fixtures.mkdir()
                reference = fixture(fixtures, case)
                expected_hash = digest(reference) if reference else None
                for turn in range(1 + args.rounds * 2):
                    phase = "calibration" if turn == 0 else ("fresh" if turn % 2 else "warm")
                    rep = (turn + 1) // 2
                    # Alternate the first build in each phase across pairs.
                    order = list(builds)
                    if (rep + (phase == "warm")) % 2:
                        order.reverse()
                    for role in order:
                        name = f"{case}-{rep:02d}-{phase}-{role}"
                        row = dict(case=case, build=role, phase=phase, rep=rep, name=name)
                        data["trials"].append(row)
                        profile = root / f"{case}-{role}-{rep:02d}-profile"
                        source = reference
                        if case == "quick":
                            directory = root / f"quick-{len(data['trials']):04d}"
                            directory.mkdir()
                            source = directory / reference.name
                            shutil.copyfile(reference, source)
                        require(display_modes() == data["platform"]["displays"],
                                "Display settings changed while benchmarking")
                        template[role] = trial(builds[role], case, source, profile, row,
                                               out / f"{name}.png", template[role], args)
                        require(expected_hash == row["archive_sha256"], "Test samples changed")
                        save()
                        print(name, row.get("matched_ms", row.get("all_paths_observed_ms",
                                                                  row.get("hwnd_ms"))), flush=True)
        for role, path in builds.items():
            require(binding(path) == data["builds"][role], "Binary or runtime changed")
        data["complete"] = True
    except Exception as error:
        data["error"] = repr(error)
        raise
    finally:
        save()


if __name__ == "__main__":
    main()
