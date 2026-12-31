"""Check archived Win32 workbench receipts and owned PNGs without starting a program."""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re

import workbench_record

ROOT = Path(__file__).resolve().parents[2]
ORIGINAL = "d612aa48da5475686456d88b0f7413105e9864f73a08835574e7afffff2e300d"

# These auxiliary views were saved by pre-e784ddd scripts outside their JSON
# capture arrays. No automatic acceptance of other unindexed images.
LATE = {
    "workbench/windows-004/tool_lifetime/02-editor.png":
        "a5b92bcda1ef25fe600d87c133a9247adb1daa105cbab1d616025f8aeaadab00",
    "workbench/upgrade-004/migration/01-original.png":
        "b555261c26af33d1fa13b836b57a75232591c33d3cfbbf231b6d9d630b3e5941",
}


def check(condition, detail):
    if not condition:
        raise ValueError(detail)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def launch(run, *, legacy=False):
    check(run["pid"] > 0 and run["exit"] == 0 and run["children_after_grace"] == []
          and not run.get("forced_cleanup") and run["webview_instrumented"] is legacy
          and re.fullmatch("QzBench[0-9a-f]{32}", run["desktop"]), "Incomplete private Job")
    if legacy:
        check(run["sha256"] == ORIGINAL, "Unexpected migration source")
    else:
        check((run["window"]["dpi"], run["window"]["hz"]) == (144, 160),
              "Different display conditions")
    for child in run.get("secondary", []):
        check(child["pid"] > 0 and child["exit"] == 0, "Handoff failed")


def audit(root, folder, *, pixels=False):
    check(re.fullmatch(r"[\w-]+/[\w-]+", folder), "Expected two relative directory names")
    path = root / folder
    entries = [p for p in path.glob("*.json") if p.name in ("receipt.json", "workbench.json")]
    check(len(entries) == 1, "Missing or ambiguous receipt " + folder)
    source, = entries
    data = json.loads(source.read_text(encoding="utf-8"))
    frames, counts = {}, Counter()
    desktops = set()

    def frame(case, name, sha):
        key = case + "/" + name
        check(key not in frames and re.fullmatch(r"[\w-]+/[\w.-]+\.png", key),
              "Duplicate or unexpected capture " + key)
        frames[key] = sha

    def run_process(run, *, legacy=False):
        launch(run, legacy=legacy)
        check(run["desktop"] not in desktops, "Reused desktop")
        desktops.add(run["desktop"])
        counts["legacy" if legacy else "launches"] += 1
        counts["secondary"] += len(run.get("secondary", []))

    if source.name == "workbench.json":
        workbench_record.verify(path, data)
        binary = data["hash"]
        check(data["binary"] == "qing-zip.exe" and data["cases"], "Missing workbench cases")
        scenarios = set(data["cases"])
        for case, result in data["cases"].items():
            check(result["status"] == "passed" and result["runs"], "Failed case " + case)
            runs = result["runs"]
            for run in runs:
                run_process(run)
            if "baseline" in result:
                run_process(result["baseline"], legacy=True)
            for view in [*runs, result.get("baseline", {}), result.get("workbench", {})]:
                for image in view.get("captures", []):
                    frame(case, image["image"], image["sha256"])
    else:
        binary = data["build"]["sha256"]
        check(data["complete"] and not data.get("error"), "Partial F6 receipt")
        scenarios = set()
        for trial in data["trials"]:
            case = trial["case"]
            check(case not in scenarios and trial["outputs"] and trial["count"] ==
                  {"archive": 121, "large": 100000, "folders": 3}[case], "Bad F6 fixture")
            if case != "folders":
                check(trial["page_rows"] == 14, "Unexpected PageUp distance")
            scenarios.add(case)
            run_process(trial)
            for name, image in trial["captures"].items():
                frame(case, name, image["sha256"])

    check(re.fullmatch("[0-9a-f]{64}", binary), "Invalid program digest")
    check(scenarios == {f.split("/")[0] for f in frames}, "Case without a capture")
    counts.update(cases=len(scenarios), indexed=len(frames))
    for name, value in LATE.items():
        if name.startswith(folder + "/"):
            key = name.removeprefix(folder + "/")
            check(key not in frames, "Previously unindexed capture changed")
            frames[key] = value
            counts["late"] += 1
    actual = {p.relative_to(path).as_posix(): p for p in path.rglob("*.png")}
    check(frames.keys() == actual.keys(), f"PNG set mismatch {frames.keys() ^ actual.keys()}")
    for name, file in actual.items():
        check(digest(file) == frames[name], "PNG digest mismatch " + str(file))
        if pixels:
            from PIL import Image, ImageStat
            with Image.open(file) as image:
                check(image.format == "PNG" and image.mode == "RGB"
                      and max(ImageStat.Stat(image).stddev) > 4, "Blank image " + name)
    counts["png"] = len(actual)
    return binary, scenarios, counts, digest(source)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folders", nargs="*", help="Subdirectories of evidence, e.g. workbench/check-006")
    parser.add_argument("--pixels", action="store_true", help="Decode all RGB PNGs and reject blank images")
    parser.add_argument("--index", type=Path, help="Check the inventory in windows-evidence.md")
    args = parser.parse_args()
    if bool(args.folders) == bool(args.index):
        parser.error("Provide folders or --index")
    aliases, rows = {}, {}
    if args.index:
        for line in args.index.read_text(encoding="utf-8").splitlines():
            if not line.startswith("| "):
                continue
            fields = [f.strip() for f in line.strip("|").split("|")]
            if len(fields) == 2 and re.fullmatch("[0-9a-f]{64}", fields[-1]):
                key, value = fields
                check(value not in aliases and key not in aliases.values(), "Duplicate binary identity")
                aliases[value] = key
            elif re.match(r"^(workbench|browser-model|desktop)/", fields[0]):
                check(len(fields) == 6 and fields[0] not in rows, "Malformed or repeated inventory row")
                rows[fields[0]] = fields[1:]
        check(aliases and rows, "Missing inventory")
    counts = Counter()
    for name in args.folders or rows:
        binary, cases, stats, sha = audit(ROOT / "evidence", name, pixels=args.pixels)
        counts.update(stats)
        result = [aliases.get(binary, binary), str(len(cases)), str(stats["launches"]),
                  str(stats["png"]), sha]
        if rows:
            check(rows[name] == result, "Index differs for " + name)
        print("|", " | ".join([name, *result]), "|")
    print(dict(counts))


if __name__ == "__main__":
    main()
