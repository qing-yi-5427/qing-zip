"""Optional predeclared dark surfaces for translucent private windows.

The regular transition score is retained. A different surface counts only on
full RGB equality with a separately pinned, untimed calibration of the same
application. Never learn from a timed screenshot or a timeout.
"""
from __future__ import annotations

import json
from pathlib import Path
import re

from PIL import Image

from host import digest, require
from transition import matched, regions_match


def serialized(value):
    # Win32 returns rectangles as tuples. JSON represents them as arrays.
    return json.loads(json.dumps(value))


def declarations(items, cases):
    result = {}
    for role, case, run, sha in items:
        require(role in ("baseline", "candidate") and case in cases and
                re.fullmatch(r"ab\d+-paired-\d+", run) and re.fullmatch("[0-9a-f]{64}", sha),
                "Expected a pinned sibling calibration")
        key = f"{role}/{case}"
        pins = result.setdefault(key, {})
        require(run not in pins and len(pins) < 2, "At most two independent dark references")
        pins[run] = sha
    return result


def verified_image(folder, row, name):
    entry = row["captures"][name]
    expected = f"{row['case']}-{row['build']}-00-{name}.png"
    path = folder / expected
    require(entry["path"] == expected and path.resolve(strict=True) == path and
            digest(path) == entry["sha256"], "Unexpected calibration image")
    with Image.open(path) as im:
        require(im.format == "PNG" and im.mode == "RGB", "Expected RGB calibration PNG")
        return im.copy()


def references(out, data, current):
    role, case = current["build"], current["case"]
    pins = data.get("dark_references", {}).get(f"{role}/{case}", {})
    if not pins:
        return {}
    key = f"{role}/{case}"
    require(declarations([(role, case, run, sha) for run, sha in pins.items()],
                         data["cases"]) == {key: pins}, "Invalid dark references")
    out = Path(out).resolve(strict=True)
    require(out.name == "ui" and current["rep"] == 0 and not data["diagnostic"],
            "Expected paired release calibration")
    by_sha = {}
    for run, sha in pins.items():
        folder = out.parent.parent / run / "ui"
        path = folder / "paired.json"
        require(folder != out and path.resolve(strict=True) == path and digest(path) == sha,
                "Unverified independent calibration")
        prior = json.loads(path.read_bytes())
        require(not prior["diagnostic"] and prior["builds"][role] == data["builds"][role]
                and prior["started"] < data["started"]
                and all(prior[k] == serialized(data[k])
                        for k in ("platform", "client", "monitors", "reference_commit")),
                "Different calibration build or display environment")
        found = [r for r in prior["trials"]
                 if (r["rep"], r["build"], r["case"]) == (0, role, case)]
        require(len(found) == 1, "Expected one untimed calibration")
        row = found[0]
        require(row["exit"] == 0 and not row.get("forced_cleanup") and
                not row["children_after_grace"] and not row["compilers_at_start"] and
                all(row.get(k) == current.get(k) for k in ("archive_sha256", "webview_version",
                                                            "webview_instrumented")) and
                row["window"] == serialized(current["window"]),
                "Different calibration input, process or window")
        for name in ("light", "dark"):
            old, new = row["steps"][name], current["steps"][name]
            require(all(old[k] == serialized(new[k]) for k in ("event", "state")),
                    "Different calibration action or state")
        require(row["captures"]["light"] == current["captures"]["light"],
                "Different starting surface")
        light = verified_image(folder, row, "light")
        dark = verified_image(folder, row, "dark")
        require(light.size == dark.size and light != dark, "Missing dark transition")
        by_sha[row["captures"]["dark"]["sha256"]] = dark
    return by_sha


def exact_match(frames, score, image):
    # Never replace a normal match. Require the same changed-region and
    # result-box checks, plus exact full-image equality for the alternate.
    if not frames or not regions_match(score) or matched(score):
        return None
    # A decoded PNG and an in-memory capture may have different PIL classes.
    # Compare every channel, independent of encoder metadata.
    if image.mode != "RGB":
        return None
    pixels = image.tobytes()
    return next((sha for sha, ref in frames.items() if ref.mode == "RGB" and
                 ref.size == image.size and ref.tobytes() == pixels), None)
