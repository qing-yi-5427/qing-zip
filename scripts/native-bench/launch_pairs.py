"""Alternate two instrumented native builds, keeping identical non-UI payloads.

This diagnostic records spans from inside the program. For perceived startup
and interaction use the uninstrumented private-window A/B harness instead.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from benchmark import binding, fixture
from host import digest, require, temporary_data
from launch_times import PHASES, measure
from metrics import distribution, platform_info

OBSERVED = ("create_suspended_ms", "before_resume_ms", "resume_to_main_ms",
            "hwnd_observed_ms", "uia_observed_ms")
ROLES = ("control", "change")


def summarize(pairs):
    out = {}
    for case, state in sorted({(p["case"], p["state"]) for p in pairs}):
        subset = [p for p in pairs if p["case"] == case and p["state"] == state]
        records = out[f"{case}-{state}"] = {}
        for scope, chosen in (("all", subset),
                              ("quiet", [p for p in subset if not p["observed_compilers"]])):
            metrics = records[scope] = {}
            for name in (*OBSERVED, *PHASES):
                measurements = {k: [pair[k].get(name, pair[k]["stage_ms"].get(name))
                                    for pair in chosen] for k in ROLES}
                left, right = (measurements[k] for k in ROLES)
                diff = [y - x for x, y in zip(left, right, strict=True)]
                metrics[name] = dict(control=distribution(left), change=distribution(right),
                                     paired_delta=distribution(diff), lower=sum(v < 0 for v in diff))
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in (*ROLES, "out"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--cases", choices=("home", "archive", "large"),
                        nargs="+", default=["home", "archive", "large"])
    parser.add_argument("--rounds", type=int, default=10)
    args = parser.parse_args()
    require(args.rounds > 0, "Positive rounds required")
    executables = {k: getattr(args, k).resolve(strict=True) for k in ROLES}
    builds = {k: binding(path) for k, path in executables.items()}
    control, change = (builds[k] for k in ROLES)
    require(control["sha256"] != change["sha256"], "Choose different executables")
    others = [{k: v for k, v in b["package"].items() if k != "qing-zip.exe"} for b in builds.values()]
    require(others[0] and others[0] == others[1], "Non-UI payloads differ")
    args.out.mkdir(parents=True, exist_ok=False)
    pairs = []
    report = dict(platform=platform_info(), builds=builds, units="milliseconds unless suffixed _us",
                  purpose="Instrumented paired startup. Quiet excludes concurrent compilers "
                          "observed before or after either launch.", sources={}, pairs=pairs)
    receipt = args.out/"launch-pairs.json"
    for case in args.cases:
        with temporary_data() as root:
            sample = fixture(root, case)
            initial = report["sources"][case] = digest(sample) if sample else None
            for i in range(args.rounds):
                for j, state in enumerate(("fresh", "reused")):
                    order = ROLES if (i+j) % 2 == 0 else ROLES[::-1]
                    pair = dict(case=case, state=state, round=i, order=order)
                    for kind in order:
                        pair[kind] = measure(executables[kind], root/f"{kind}-{i}", sample)
                    pair["observed_compilers"] = sorted(set().union(
                        *(pair[k]["observed_compilers"] for k in ROLES)))
                    pairs.append(pair)
                receipt.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf8")
            if sample:
                require(digest(sample) == initial, "Archive changed")
            report["summary"] = summarize(pairs)
            for state in ("fresh", "reused"):
                spans = report["summary"][case+"-"+state]["all"]
                print(case, state, {k: round(spans[k]["paired_delta"]["median"], 2)
                      for k in ("gpui_platform", "window_returned", "uia_observed_ms")}, flush=True)
    require(builds == {k: binding(path) for k, path in executables.items()}, "Build changed")
    receipt.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf8")


if __name__ == "__main__":
    main()
