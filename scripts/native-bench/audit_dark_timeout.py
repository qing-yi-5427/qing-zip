"""Diagnose failed legacy dark transitions offline. Never accept a failed run.

The legacy frame, navigation bar and list use the reviewed 144 DPI layout.
Coordinates are [left, top, right, bottom) in the original full window PNG.
RGB differences here diagnose the failure. Only the original grayscale mask
and thresholds in transition.py decide whether the observation matched.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re

from PIL import ImageChops, ImageStat

from audit_pair import measurement_cohort
from host import require
from scenes import first
from transition import Transition, matched
from verify import validate_capture

SIZE = (1672, 1213)
REGIONS = {
    "full": (0, 0, *SIZE),
    "apparent_client": (11, 2, 1661, 1202),
    "top": (11, 2, 1661, 72),
    "sidebar": (11, 72, 323, 1160),
    "work": (323, 72, 1642, 1160),
    "rows": (323, 330, 1642, 1106),
    "footer": (11, 1160, 1661, 1202),
    "left_border": (0, 0, 11, 1213),
    "moon": (1400, 9, 1449, 62),
}


def differences(reference, actual):
    change = ImageChops.difference(reference, actual)
    result = {}
    for name, rect in REGIONS.items():
        stats = ImageStat.Stat(change.crop(rect))
        result[name] = dict(rect=list(rect), avg_rgb_difference=sum(stats.sum)/sum(stats.count),
                            max_channel_difference=max(v for _, v in stats.extrema),
                            abs_rgb_sum=int(sum(stats.sum)))
    return result


def capture(directory, row, name):
    filename = f"{row['case']}-baseline-{row['rep']:02d}-{name}.png"
    image = row["captures"][name]
    require(image["path"] == filename and re.fullmatch("[0-9a-f]{64}", image["sha256"]),
            "Unexpected capture")
    return validate_capture(directory / filename, image["sha256"], SIZE)


def diagnose(path, data, digest):
    require(data["complete"] is False and not data["diagnostic"] and
            data["client"] == [1650, 1200], "Expected a failed Release run at reviewed size")
    failed = data["trials"][-1]
    case = failed["case"]
    require(case in ("archive", "large") and failed["build"] == "baseline" and
            1 <= failed["rep"] <= data["rounds"] and failed["forced_cleanup"] is True,
            "Not the final failed legacy trial")
    reference, = (r for r in data["trials"] if not r["rep"] and
                  r["case"] == case and r["build"] == "baseline")
    geometry = failed["window"]
    require(geometry == reference["window"] and geometry["client"] == [0, 0, 1650, 1200]
            and geometry["dpi"] == 144 and geometry["window_class"] == "Tauri Window"
            and failed["archive_sha256"] == reference["archive_sha256"],
            "Window or archive changed")
    dark = reference["steps"]["dark"]
    step = failed["steps"]["dark"]
    require(step["event"] == dark["event"] and dark["state"]["first"] == first("dark", case)
            and dark["state"]["document_visible"], "Invalid reference or trigger")
    light_image = capture(path.parent, reference, "light")
    dark_image = capture(path.parent, reference, "dark")
    actual = capture(path.parent, failed, "timeout-dark")
    target = Transition(light_image, dark_image)
    readings = step["readings"]
    require(readings and all(0 < cost <= t and not matched(score) for t, cost, score in readings)
            and all(a[0] < b[0] for a, b in zip(readings, readings[1:]))
            and "observed_ms" not in step and "Unmatched transition dark" in data["error"],
            "Inconsistent timeout")
    score = target.compare(actual)
    require(target.reference == dark["reference"] and score == readings[-1][2],
            "Original mask or final score differs")
    index = len(readings)-1
    while index and readings[index-1][2] == score:
        index -= 1
    return dict(file=path.parent.name+"/"+path.name, sha256=digest, rep=failed["rep"],
                started_utc=failed["started_utc"], forced_cleanup=failed["forced_cleanup"],
                window=geometry, timeout_image=failed["captures"]["timeout-dark"],
                reference_image=reference["captures"]["dark"], failure=data["error"],
                samples=len(readings), final_ms=readings[-1][0], score=score,
                same_score_since_ms=readings[index][0], stable_score_samples=len(readings)-index,
                regions=differences(dark_image, actual))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--paired", nargs="+", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    names, runs, reports = set(), [], []
    for path in args.paired:
        require(path.name == "paired.json" and path.parent.name not in names, "Duplicate run")
        names.add(path.parent.name)
        raw = path.read_bytes()
        run = json.loads(raw)
        runs.append(run)
        reports.append(diagnose(path, run, hashlib.sha256(raw).hexdigest()))
    measurement_cohort(runs)
    require(all(r["builds"] == runs[0]["builds"] and r["platform"] == runs[0]["platform"]
                for r in runs), "Different builds or hosts")
    with args.out.open("x", encoding="utf-8") as output:
        json.dump(dict(method=__doc__, results=reports), output, indent=2, ensure_ascii=False)
    print("Replayed", len(runs), "dark timeouts. All remain FAILED.")


if __name__ == "__main__":
    main()
