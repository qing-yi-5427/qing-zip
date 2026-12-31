"""Stable-idle comparison for two trusted x64 qing-zip releases.

Default only verifies sources, packages and reviewed AB21 references. Nothing
launches except with the exact --measure flag and the SHA of a fresh plan.

From the worktree, use the same TEMP/TMP/TMPDIR as classic-comparison.md:
  $argsIdle = @('--candidate', "$new/qing-zip.exe", '--pin', $pin, '--run', 'idle-review-01')
  python -B -X utf8 scripts/native-bench/idle_pair.py @argsIdle --prepare --rounds 2
Start observe_compilers.ps1 and classic_session.py with that run as for AB11.
  python -B -X utf8 scripts/native-bench/idle_pair.py @argsIdle --measure --plan-sha256 $plan
Once both observers have ended, audit without launching any application:
  python -B -X utf8 scripts/native-bench/idle_pair.py @argsIdle --audit --plan-sha256 $plan --receipt-sha256 $receipt

One pair per case takes around 90 seconds. --rounds 1 is diagnostic only.
No UIA, CDP, visible desktop, input simulation or shell actions. DwmFlush is
a driver-side clock proxy, not a GPUI frame, user-input or presentation timer.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import tempfile
import time

import benchmark
from classic_inputs import (BASE, GUI, ROOT, check_builds, destination, prepare_host, primary,
                            sources)
from classic_session import samples
from host import digest, ms, private_app, require, temporary_data
from idle_audit import CASES, TEMPLATES, analyze, pixels, schedule, template, window
from idle_signals import FLUSH_SAMPLES, SECONDS, SETTLE, clock_points, proxy
from inputs import WindowInput
from metrics import competing_compilers
from native_pair import check_json, now, save
from sensitivity import compiler_windows, instant


COMPILER_LOG = "compiler-observations.txt"
SESSION_LOG = "session-observations.txt"


def trusted_exe(candidate):
    # Reject remote and unrelated paths lexically before opening a file.
    path = candidate.absolute()
    require(path.parent.parent.parent == ROOT/"dist" and path.name == "qing-zip.exe"
            and re.fullmatch("[A-Za-z0-9_-]+", path.parent.parent.name)
            and re.fullmatch("qing-zip-[A-Za-z0-9._-]+-portable", path.parent.name),
            "Use the reviewed local portable tree")
    return path


def bindings(args):
    packages = check_builds(trusted_exe(args.candidate), args.pin)
    require(packages["baseline_archive_sha256"] ==
            "e6d55f047ec85f04ecad13f70096c6efdca5aeabc6af104212f83519cbae6d2a"
            and packages["baseline_manifest_sha256"] ==
            "7fd2e81dc225afb67209c8dd763bdbf31670468fbdf25a617f8e42a9b4354afd",
            "Unexpected 0.18.0 reference archive or manifest")
    scripts = sources()
    for name in ("idle_pair.py", "idle_signals.py", "idle_audit.py"):
        scripts["scripts"][name] = digest(Path(__file__).resolve(strict=True).with_name(name))
    for key in TEMPLATES:
        template(*key)  # validate the pinned PNGs at preparation and replay
    return dict(schema=1, run=args.run, packages=packages, sources=scripts,
                inputs={case: GUI[case] for case in CASES},
                templates={"/".join(key): value for key, value in TEMPLATES.items()},
                controls=dict(settle_seconds=SETTLE, idle_seconds=SECONDS, sample_hz=1,
                              dwm_calls=FLUSH_SAMPLES, client=[1650, 1200],
                              profiles="new isolated per launch"))


def host_check(host):
    require(prepare_host() == host, "System, session or dedicated temporary directory changed")
    require(Path(tempfile.gettempdir()).resolve() == Path(host["temporary_root"]),
            "Python is using a different temporary root")


def prepare(args, folder):
    require(not folder.exists(), "Use a fresh run name")
    cases, rounds = args.cases or list(CASES), args.rounds if args.rounds is not None else 2
    list(schedule(cases, rounds))
    plan = bindings(args)
    plan.update(cases=cases, rounds=rounds, host=prepare_host(), prepared_utc=now())
    host_check(plan["host"])
    folder.mkdir()
    print("plan", save(folder/"plan.json", plan), "pairs", rounds*len(cases), flush=True)


def read_bound(path, pin):
    require(pin and digest(path) == pin, "Untrusted or changed "+path.name)
    data = json.loads(path.read_bytes())
    require(digest(path) == pin, "Receipt changed during read")
    return data


def plan_for(args, folder):
    require(folder.resolve(strict=True) == folder and folder.parent == BASE,
            "Unexpected evidence directory")
    plan = read_bound(folder/"plan.json", args.plan_sha256)
    require(all(plan[k] == v for k, v in bindings(args).items()), "Inputs changed since preflight")
    list(schedule(plan["cases"], plan["rounds"]))
    primary(plan["host"]["platform"])
    return plan


def running_logs(folder, plan):
    for log, header in ((COMPILER_LOG, "utc action name pid started_utc"),
                        (SESSION_LOG, "utc action flag")):
        lines = (folder/log).read_text(encoding="utf-8-sig").splitlines()
        require(len(lines) >= 2 and lines[0] == header and lines[1].split()[1:2] == ["begin"]
                and instant(plan["prepared_utc"]) <= instant(lines[1].split()[0]) <= instant(now())
                and all(line.split()[1:2] != ["end"] for line in lines[1:]),
                "Start fresh compiler and WTS observers before measurement")
    require(not (folder/"concluded.txt").exists(), "Already concluded")


def capture(image, path):
    with path.open("xb") as out:
        image.save(out, format="PNG")
    return digest(path)


def geometry(app, hwnd, row, monitor):
    view = json.loads(json.dumps(app.info(hwnd)))
    window(view, row["build"], monitor)
    # Archive caption publication may follow the list. The geometry,
    # window class and ownership checks must remain invariant.
    view.pop("title", None)
    return view


def trial(row, profile, source, folder, plan):
    role, case, name = row["build"], row["case"], row["name"]
    monitor = primary(plan["host"]["platform"])
    binding = plan["packages"]["builds"]["gui"][role]
    exe = Path(binding["path"])
    require(not profile.exists() and benchmark.binding(exe) == binding,
            "Unexpected executable, runtime or reused profile")
    reference = template(case, role)
    home = role if case == "home" else None
    expected = benchmark.signal_crop(reference, home)
    require((source is None) == (case == "home")
            and (source is None or source == profile.parent/"年度档案.zip"), "Unexpected fixture path")
    row["archive_sha256"] = digest(source) if source else None
    require(row["archive_sha256"] == GUI[case], "Unexpected ordinary archive")
    row["compilers_at_start"] = competing_compilers()
    require(not row["compilers_at_start"], "Compiler appeared before launch")
    row["started_utc"] = now()
    with private_app(exe, [source] if source else [], profile, row) as app:
        hwnd = app.hwnd()
        row["hwnd_ms"] = ms(app.start)
        WindowInput(app, hwnd).resize(1650, 1200)
        row["resize_ms"] = ms(app.start)
        geometry(app, hwnd, row, monitor)
        image = benchmark.wait_content(app, hwnd, expected, row, home)
        row["window"] = geometry(app, hwnd, row, monitor)
        row["capture_sha256"] = capture(image, folder/(name+".png"))
        pixels(row, reference, image)
        row["pre"] = proxy(app, hwnd, row)
        time.sleep(SETTLE)
        clock_points(app, hwnd, row)
        row["post"] = proxy(app, hwnd, row)
        row["after_window"] = geometry(app, hwnd, row, monitor)
        image = app.capture(hwnd)
        row["final_capture_ms"] = ms(app.start)
        row["after_sha256"] = capture(image, folder/(name+"-after.png"))
        pixels(row, reference, image)
    row.update(ended_utc=now(), compilers_after=competing_compilers(),
               archive_after=digest(source) if source else None)
    require(row["archive_after"] == GUI[case], "Source changed on exit")


def measure(args, folder, plan):
    require({p.name for p in folder.iterdir()} == {"plan.json", COMPILER_LOG, SESSION_LOG},
            "Unexpected evidence or a previous attempt; use a new run")
    host_check(plan["host"])
    running_logs(folder, plan)
    report = dict(plan_sha256=args.plan_sha256, trials=[], started=now(), complete=False)
    save(folder/"started.json", dict(plan_sha256=args.plan_sha256, started=report["started"]))
    try:
        with temporary_data() as root:
            require(root.parent == Path(plan["host"]["temporary_root"]), "Wrong scratch area")
            archives = {case: benchmark.fixture(root, case) for case in plan["cases"]}
            for row in schedule(plan["cases"], plan["rounds"]):
                host_check(plan["host"])
                running_logs(folder, plan)
                report["trials"].append(row)
                trial(row, root/row["name"], archives[row["case"]], folder, plan)
                save(folder/(row["name"]+".json"), row)
                print(row["name"], "Job CPU %", round(row["idle"]["core_percent"], 4), flush=True)
                host_check(plan["host"])
        report["ended"] = now()
        require(plan_for(args, folder) == plan, "Measurement inputs changed")
        report["complete"] = True
    except BaseException as error:
        report["error"] = repr(error)
        raise
    finally:
        (folder/"concluded.txt").touch(exist_ok=False)
        print("receipt", save(folder/"run.json", report), flush=True)


def audit(args, folder, plan):
    report = read_bound(folder/"run.json", args.receipt_sha256)
    pins = {log: digest(folder/log) for log in (COMPILER_LOG, SESSION_LOG)}
    result = analyze(plan, report, folder, compiler_windows(folder/COMPILER_LOG),
                     samples(folder/SESSION_LOG))
    for step, row in zip(schedule(plan["cases"], plan["rounds"]), report["trials"], strict=True):
        path = folder/(step["name"]+".json")
        check_json(path, row, digest(path))
    require(all(digest(folder/name) == sha for name, sha in pins.items())
            and digest(folder/"plan.json") == args.plan_sha256
            and digest(folder/"run.json") == args.receipt_sha256, "Evidence changed during audit")
    result.update(plan_sha256=args.plan_sha256, receipt_sha256=args.receipt_sha256, observers=pins)
    path = folder/"analysis.json"
    if args.recheck:
        check_json(path, result, args.recheck)
        print("rechecked", args.recheck)
    else:
        print("analysis", save(path, result))
    print("strict_eligible", result["strict_eligible"], result["warnings"])
    for case, item in result["cases"].items():
        print(case, item["modes"], (item["paired"] or {}).get("job_core_percent"))
    require(not args.strict or result["strict_eligible"], "Ineligible idle batch, preserve diagnostics")


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    p.add_argument("--candidate", type=Path, required=True)
    p.add_argument("--pin", required=True, help="Trusted SHA-256 of build.json")
    p.add_argument("--run", help="New idle-* folder under evidence/baseline")
    mode = p.add_mutually_exclusive_group()
    for name in ("prepare", "measure", "audit"):
        mode.add_argument("--"+name, action="store_true")
    p.add_argument("--cases", nargs="+", choices=CASES)
    p.add_argument("--rounds", type=int)
    p.add_argument("--plan-sha256")
    p.add_argument("--receipt-sha256")
    p.add_argument("--recheck")
    p.add_argument("--strict", action="store_true")
    args = p.parse_args(argv)
    if not args.prepare and (args.cases or args.rounds is not None):
        p.error("Cases and rounds are fixed during --prepare")
    if not args.audit and (args.receipt_sha256 or args.strict or args.recheck):
        p.error("Receipt, strict and recheck options require --audit")
    for pin in (args.pin, args.plan_sha256, args.receipt_sha256, args.recheck):
        if pin is not None and not re.fullmatch("[a-f0-9]{64}", pin):
            p.error("Expected a lowercase SHA-256")
    if bool(args.measure or args.audit) != bool(args.plan_sha256):
        p.error("--measure and --audit require --plan-sha256")
    if not any((args.prepare, args.measure, args.audit)):
        print("checked", bindings(args)["packages"]["candidate_commit"], "no launch")
        return
    if not args.run or not re.fullmatch("idle-[A-Za-z0-9_-]{1,48}", args.run):
        p.error("Use a dedicated idle-* run")
    folder = destination(args.run)
    if args.prepare:
        prepare(args, folder)
    elif args.measure:
        measure(args, folder, plan_for(args, folder))
    else:
        if not args.receipt_sha256:
            p.error("--audit requires --receipt-sha256")
        audit(args, folder, plan_for(args, folder))


if __name__ == "__main__":
    main()
