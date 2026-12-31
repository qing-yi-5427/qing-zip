"""Find one synthetic file by exact accessible name under two owned Windows HWNDs.

Diagnostic only. The UIA provider can change timing. No debug port, DOM, live
desktop, clipboard, foreground, file extraction, global input or installation.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import time

import win32gui

from benchmark import MARKER, binding, fixture
from host import SCRIPTS, digest, ms, private_app, require, temporary_data
from inputs import WindowInput
from metrics import competing_compilers, distribution, platform_info
from native_access import Access
from paired_ui import build_binding
from stage_release import verify_release
from verify import validate_package

CLIENT = [1650, 1200]


def clock():
    return datetime.now(timezone.utc).isoformat()


def locate(ui, condition, target, role=None, focus=False):
    """Never query desktop roots. Cache only descendants with this exact name."""
    app, hwnd = ui.app, ui.hwnd
    app.check(hwnd)
    rows = ui.root.FindAllBuildCache(ui.api.TreeScope_Descendants, condition, ui.query)
    if not rows.Length:
        return None
    owners = app.pids()
    x, y = win32gui.ClientToScreen(hwnd, (0, 0))
    for i in range(rows.Length):
        row = rows.GetElement(i)
        require(row.CachedProcessId in owners and row.CachedName == target,
                "Unexpected UIA name or process")
        if role is not None and row.CachedControlType != role:
            continue
        if focus and not row.CachedHasKeyboardFocus:
            continue
        v = row.CachedBoundingRectangle
        rect = [v.left - x, v.top - y, v.right - x, v.bottom - y]
        if 0 <= rect[0] < rect[2] <= CLIENT[0] and 0 <= rect[1] < rect[3] <= CLIENT[1]:
            return dict(rect=rect, role=row.CachedControlType, pid=row.CachedProcessId,
                        focused=bool(row.CachedHasKeyboardFocus))
    return None


def measure(ui, row, target=MARKER, emit=None, role=None, focus=False, start_at=None):
    from comtypes.automation import VARIANT
    condition = ui.client.CreatePropertyCondition(ui.api.UIA_NamePropertyId, VARIANT(target))

    def read():
        return ui.read_fragment(lambda: locate(ui, condition, target, role, focus), record=row)

    if emit:
        require(not read(), "Target visible before the operation")
    start = emit() if emit else (start_at if start_at is not None else ui.app.start)
    probes = row["observations"] = []
    before = 0
    while ms(start) < 10000:
        t = ms(start)
        hit = read()
        end = ms(start)
        probes.append([t, end, bool(hit)])
        if hit:
            row.update(lower_ms=before, observed_ms=end, bound_ms=end-before, match=hit)
            time.sleep(.16)
            again = read()
            require(again and hit["pid"] == again["pid"] and hit["role"] == again["role"],
                    "File did not remain accessible")
            row["settled"] = again
            return
        before = t
        time.sleep(.01)
    raise TimeoutError("No accessible member in this owned client")


def events(plan, case, row, source):
    """Only replay calibrated clicks and a fixed query in this verified layout."""
    from scenes import SEARCH

    role = row["role"]
    reference = next(t for t in plan["trials"]
                     if t["rep"] == 0 and t["build"] == role and t["case"] == case)
    require(reference["archive_sha256"] == digest(source), "Archive differs from calibration")
    for name in ("dpi", "hz", "client", "monitor"):
        require(list_or_value(reference["window"][name]) == list_or_value(row["window"][name]),
                "Layout differs from calibration")
    steps = reference["steps"]
    scale = row["window"]["dpi"] / 96
    expected = {"baseline": [(408, 304), (1258, 184), (1438, 112), (1252, 186)],
                "candidate": [(656, 252), (1414, 190), (1605, 113), (1432, 228)]}
    points = [steps[k]["event"] for k in ("sort_desc", "search_focus", "extract_menu", "first_dialog")]
    require(row["window"]["dpi"] == 144 and scale == 1.5 and
            all(len(e) == 3 and e[0] == "click" and
                tuple(round(v * scale) for v in e[1:]) == pt
                for e, pt in zip(points, expected[role])) and
            steps["search"]["event"] == ["text", SEARCH] and steps["clear"]["event"] == ["key", 27],
            "Unexpected input or screen geometry")
    return points


def list_or_value(v):
    return list(v) if isinstance(v, tuple) else v


def inspect_actions(ui, row, plan, case, source, output):
    from scenes import SEARCH, first
    sort, search, menu, dialog = events(plan, case, row, source)
    control = WindowInput(ui.app, ui.hwnd, webview=row["role"] == "baseline")
    steps = row["steps"] = {}
    for key, emit in (("sort_desc", lambda: control.click(*sort[1:])),
                      ("extract_menu", lambda: control.click(*menu[1:])),
                      ("first_dialog", lambda: control.click(*dialog[1:])),
                      ("search", lambda: control.text(SEARCH)),
                      ("clear", lambda: control.key(27))):
        if key == "search":
            control.click(*search[1:])
            time.sleep(.25)
        expected_role = row["match"]["role"]
        if key == "extract_menu":
            name = "解压到…" if row["role"] == "baseline" else "普通解压…"
            expected_role = Access.MENU
        elif key == "first_dialog":
            name, expected_role = "保存到", Access.EDIT
        else:
            name = first(key, case)
            if key == "search" and row["role"] == "baseline":
                name += " 根目录"
        step = steps[key] = {"target": name}
        measure(ui, step, name, emit, expected_role, focus=key == "first_dialog")
        if row["round"] in (0, 1):
            save_capture(ui.app, ui.hwnd, row, step, output, "-" + key)
        if key == "first_dialog":
            control.key(27)
            time.sleep(.25)
            observe = row["return_to_listing"] = {}
            # Verify that the original sorted member is available before searching.
            observe_start = time.perf_counter()
            measure(ui, observe, first("sort_desc", case), role=row["match"]["role"],
                    start_at=observe_start)
        time.sleep(.09)


def save_capture(app, hwnd, row, step, output, key):
    time.sleep(.85)
    p = output / (row["role"] + "-" + str(row["round"]) + key + ".png")
    app.capture(hwnd).save(p)
    step.update(image=p.name, image_sha256=digest(p))


def reference(args, builds):
    if not args.paired and not args.paired_sha256:
        return None
    path = args.paired
    require(path and path.is_relative_to(SCRIPTS.parent / "evidence") and
            digest(path) == args.paired_sha256,
            "Verify the original paired results")
    data = json.loads(path.read_bytes())
    require(data["complete"] and not data["diagnostic"] and data["rounds"] == 10
            and data["first_sort"] and data["interaction_load"] and data["client"] == CLIENT
            and args.case in data["cases"] and all(
                data["builds"][r]["sha256"] == builds[r]["sha256"] for r in builds)
            and data["builds"]["candidate"]["build_json_sha256"] == args.pin,
            "Missing paired Release reference")
    return data


def action_summary(rows, measured):
    for role, fields in measured.items():
        trials = [x for x in rows if x["role"] == role and x["round"]]
        for name in ("sort_desc", "extract_menu", "first_dialog", "search", "clear"):
            actions = [t["steps"][name] for t in trials]
            for s in actions:
                calls = s["observations"]
                require(calls and calls[-1][2] and calls[-1][1] == s["observed_ms"]
                        and all(not a[2] and a[1] <= b[0] for a, b in zip(calls, calls[1:]))
                        and (calls[-2][0] if len(calls) > 1 else 0) == s["lower_ms"]
                        and s["bound_ms"] == s["observed_ms"] - s["lower_ms"], "Bad action timing")
            for field in ("observed_ms", "lower_ms", "bound_ms"):
                fields[name + "_" + field] = distribution(s[field] for s in actions)


def trial(exe, source, profile, row, output, plan, case):
    row.update(before=competing_compilers(), started=clock())
    with private_app(exe, [source], profile, row) as app:
        hwnd = app.hwnd()
        row["hwnd_ms"] = ms(app.start)
        WindowInput(app, hwnd).resize(*CLIENT)
        row["window"] = app.info(hwnd)
        require(list(row["window"]["client"][2:]) == CLIENT, "Client size changed")
        access = Access(app, hwnd)
        row["attached_ms"] = ms(app.start)
        measure(access, row)
        if row["round"] in (0, 1):
            save_capture(app, hwnd, row, row, output, "")
        if plan:
            inspect_actions(access, row, plan, case, source, output)
        del access
    row.update(ended=clock(), after=competing_compilers())


def summary(rows, rounds):
    result = {}
    for role in sorted({r["role"] for r in rows}):
        group = [r for r in rows if r["role"] == role]
        require([r["round"] for r in group] == list(range(rounds + 1)), "Missing trial")
        for r in group:
            calls = r["observations"]
            require(not r["webview_instrumented"] and r["exit"] == 0 and not r["children_after_grace"]
                    and not r.get("forced_cleanup") and not r["before"] and not r["after"]
                    and 0 < r["hwnd_ms"] <= r["attached_ms"] <= calls[0][0]
                    and all(a <= b for a, b, _ in calls)
                    and all(a[1] <= b[0] and not a[2] for a, b in zip(calls, calls[1:]))
                    and calls[-1][2] and calls[-1][1] == r["observed_ms"] <= r["lifetime_ms"]
                    and r["lower_ms"] == (calls[-2][0] if len(calls) > 1 else 0)
                    and r["bound_ms"] == r["observed_ms"] - r["lower_ms"], "Invalid trial")
        result[role] = {k: distribution(r[k] for r in group[1:]) for k in
                        ("hwnd_ms", "attached_ms", "lower_ms", "observed_ms", "bound_ms")}
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("release", "candidate", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--pin", required=True)
    parser.add_argument("--case", choices=("archive", "large"), default="large")
    parser.add_argument("--role", choices=("baseline", "candidate", "both"), default="both")
    parser.add_argument("--rounds", type=int, choices=(1, 10, 20), default=10)
    parser.add_argument("--gap-ms", type=int, choices=(0, 1000), default=0,
                        help="Delay between launches to separate order effects")
    parser.add_argument("--paired", type=lambda p: Path(p).resolve(strict=True))
    parser.add_argument("--paired-sha256")
    args = parser.parse_args()
    area = SCRIPTS.parent / "evidence"
    report = args.out.resolve()
    require(report.is_relative_to(area) and not report.exists(), "Use new local evidence")
    source = args.release.resolve(strict=True)
    cli = args.candidate.resolve(strict=True)
    paths = dict(baseline=source / "release/qing-zip.exe", candidate=cli)

    def confirm():
        old = binding(paths["baseline"])
        validate_package(old, verify_release(source), "qing-zip.exe")
        new = build_binding(cli, False)
        require(new["build_json_sha256"] == args.pin and cli.name == "qing-zip.exe",
                "Unconfirmed native package")
        return dict(baseline=old, candidate=new)

    data = dict(started=clock(), builds=confirm(), platform=platform_info(), trials=[],
                script=digest(Path(__file__)), case=args.case, role=args.role,
                rounds=args.rounds, gap_ms=args.gap_ms, complete=False)
    plan = reference(args, data["builds"])
    if plan:
        data["reference"] = args.paired_sha256
    report.mkdir(parents=True, exist_ok=False)
    try:
        with temporary_data() as root:
            require(root.is_relative_to(area), "Use isolated temporary storage")
            archive = fixture(root, args.case)
            data["archive"] = digest(archive)
            roles = list(paths) if args.role == "both" else [args.role]
            for i in range(args.rounds + 1):
                for role in (roles[::-1] if i % 2 else roles):
                    if data["trials"] and args.gap_ms:
                        time.sleep(args.gap_ms / 1000)
                    item = dict(role=role, round=i)
                    data["trials"].append(item)
                    trial(paths[role], archive, root / (role + str(i)), item, report, plan, args.case)
                    require(digest(archive) == data["archive"], "Changed input ZIP")
                    print(i, role, item["observed_ms"], flush=True)
        require(data["builds"] == confirm() and data["platform"] == platform_info()
                and digest(Path(__file__)) == data["script"], "Changed test environment")
        data["measured"] = summary(data["trials"], args.rounds)
        if plan:
            require(digest(args.paired) == args.paired_sha256, "Reference changed")
            action_summary(data["trials"], data["measured"])
        data["complete"] = True
    except Exception as error:
        data["error"] = str(error)
        raise
    finally:
        data["ended"] = clock()
        (report / "names.json").write_text(json.dumps(data, indent=2, ensure_ascii=False),
                                            encoding="utf-8")


if __name__ == "__main__":
    main()
