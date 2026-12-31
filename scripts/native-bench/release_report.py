"""Offline index of a *pinned* desktop run, with explicit whole-suite replays.

The first-pass result and replay locations stay separate. No arbitrary CLI
commands or input paths, application launches, or changes to existing evidence.
"""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
from urllib.parse import quote

from audit_workbench import ROOT, audit, check
from workbench_record import verify

EVIDENCE = ROOT / "evidence"
SHA = r"[0-9a-f]{64}"
NAME = r"[A-Za-z0-9][A-Za-z0-9_-]*"


def unique(pairs):
    obj = {}
    for key, value in pairs:
        check(key not in obj, f"Duplicate field {key}")
        obj[key] = value
    return obj


def read(path, fingerprint=None):
    content = path.read_bytes()
    if fingerprint is not None:
        check(hashlib.sha256(content).hexdigest() == fingerprint, f"Changed file {path.name}")
    return json.loads(content, object_pairs_hook=unique)


def directory(name):
    check(re.fullmatch(NAME, name), f"Invalid evidence directory {name}")
    p = EVIDENCE / name
    check(not p.is_symlink() and p.resolve() == EVIDENCE.resolve() / name,
          f"Expected local evidence folder {name}")
    return p


def replacements(specs):
    results = {}
    for spec in specs:
        match = re.fullmatch(rf"({NAME})=({NAME})/({NAME})@({SHA})", spec)
        check(match, "Use --replay SUITE=RUN/FOLDER@RECEIPT_SHA256")
        suite, run, folder, sha = match.groups()
        check(suite not in results, f"Duplicate replay for {suite}")
        results[suite] = (f"{run}/{folder}", sha)
    check(len({p for p, _ in results.values()}) == len(results), "Reused replay")
    return results


def checked_case_list(folder, cases, gui, pin=None):
    run, suite = folder.split("/")
    path = directory(run) / suite
    check(re.fullmatch(NAME, suite) and not path.is_symlink()
          and path.resolve() == path.parent.resolve() / suite, f"Invalid evidence path {folder}")
    data = read(path / "workbench.json", pin)
    check(data["hash"] == gui and data["binary"] == "qing-zip.exe"
          and list(data["cases"]) == cases, f"Program or cases changed for {folder}")
    verify(path, data)
    return data


def inventory(run, summary_sha, gui, replays, *, first_only=False):
    base = directory(run)
    check(re.fullmatch(SHA, gui) and re.fullmatch(SHA, summary_sha), "Expected a SHA-256")
    summary = read(base / "summary.json", summary_sha)
    plan = read(base / "plan.json", summary["plan_sha256"])
    suites = plan["suites"]
    passed, failed = summary["passed"], summary["failed"]
    check(plan["gui_sha256"] == gui and re.fullmatch(SHA, plan["manifest_sha256"])
          and re.fullmatch("[a-f0-9]{40}", plan["commit"]), "Unexpected build")
    check(suites and not set(passed).intersection(failed)
          and set(suites) == set(passed).union(failed), "First-pass scope mismatch")
    if first_only:
        check(not replays, "A first-pass index cannot include a replay")
    else:
        check(set(failed) == set(replays), "Provide exactly one replay per failed suite")
    check(all(not p.startswith(run + "/") for p, _ in replays.values()),
          "A replay must be in a separate run")
    result = dict(run=run, gui=gui, commit=plan["commit"], manifest=plan["manifest_sha256"],
                  first_pass=summary_sha, plan=summary["plan_sha256"], first_failures={}, results={})
    if first_only:
        result["unresolved"] = {}
        result["scheduled"] = sum(map(len, suites.values()))
    totals = Counter(cases=0, launches=0, secondary=0, png=0)
    for suite, cases in suites.items():
        check(re.fullmatch(NAME, suite) and cases and len(set(cases)) == len(cases)
              and all(re.fullmatch(NAME, c) for c in cases), "Invalid suite or case name")
        folder = f"{run}/{suite}"
        if suite in failed:
            old = checked_case_list(folder, cases, gui)
            failures = [name for name in cases if old["cases"][name]["status"] != "passed"]
            check(failures, f"Missing first-pass failure in {suite}")
            result["first_failures"][suite] = failures
            if first_only:
                check(all(item["status"] in ("passed", "failed") for item in old["cases"].values()),
                      f"Missing terminal outcome in {suite}")
                source = base / suite / "workbench.json"
                result["unresolved"][suite] = dict(cases=cases, receipt=hashlib.sha256(source.read_bytes()).hexdigest())
                continue
            folder, pin = replays[suite]
        else:
            pin = passed[suite]["receipt_sha256"]
            check(passed[suite]["cases"] == cases, f"First-pass order changed for {suite}")
        check(re.fullmatch(SHA, pin), "Invalid receipt pin")
        data = checked_case_list(folder, cases, gui, pin)
        program, names, stats, digest = audit(EVIDENCE, folder, pixels=True)
        check(names == set(cases) and gui == program and pin == digest, f"Incomplete suite {folder}")
        if suite in passed:
            check(stats == passed[suite]["totals"], f"Changed totals in {suite}")
        images = {}
        for case, entry in data["cases"].items():
            views = [*entry["runs"], entry.get("baseline", {}), entry.get("workbench", {})]
            images[case] = [cap["image"] for view in views for cap in view.get("captures", [])]
        check(all(images.values()) and sum(map(len, images.values())) == stats["png"],
              f"Unaccounted screenshots in {folder}")
        result["results"][suite] = dict(folder=folder, receipt=digest, statistics=stats, images=images)
        totals.update(stats)
    result["total"] = totals
    return result


def labels():
    rows = {}
    source = Path(__file__).with_name("suite_names.tsv")
    for line in source.read_text(encoding="utf-8").splitlines():
        key, name, ids = line.split("\t")
        check(re.fullmatch(NAME, key) and key not in rows and re.fullmatch(r"[\w 、]+", name)
              and re.fullmatch(r"[A-Z]\d\d( [A-Z]\d\d)*", ids), f"Invalid title {key}")
        rows[key] = name, ids
    return rows


def markdown(report):
    title = labels()
    results = report["results"]
    stats = report["total"]
    count = stats["cases"]
    failed = report["first_failures"]
    scheduled = report.get("scheduled", count)
    first = scheduled - sum(map(len, failed.values()))
    summary = (f"首轮记录 **{first} / {scheduled}** 通过。未完成复核的脚本保留在[失败清单](#保留的首轮失败)。"
               if report.get("unresolved") else
               f"首轮通过 **{first} / {count}**，整组复跑 {len(failed)} 个脚本。")
    lines = [
        "# qing-zip 实窗回归索引", "",
        f"程序提交 {report['commit']}　·　[首轮记录](../{report['run']}/summary.json)　·　"
        f"[用例计划](../{report['run']}/plan.json)　·　[复核数据](ledger.json)", "",
        summary +
        f"复核覆盖 {len(results)} 个脚本的 **{count}** 个场景，"
        f"{stats['launches']} 次主程序启动、{stats['secondary']} 次辅助启动和 "
        f"{stats.get('legacy', 0)} 次旧版启动，{stats['png']:,} 张截图。", "",
        "下表按原计划顺序排列，每张图片均校验摘要和非空像素。"
        "编号用于检索[迁移清单](../../docs/native/parity.md)中的相关功能，"
        "部分操作的成功不能代替整项验收或人工审美检查。", "",
        "| 功能 | 编号 | 场景 | 截图 | 回执 |", "| --- | --- | --- | --- | --- |",
    ]
    for suite, group in results.items():
        name, ids = title.get(suite, (suite, ""))
        file = f"../{group['folder']}/workbench.json"
        kind = "复跑" if suite in failed else "首轮"
        for case, images in group["images"].items():
            links = " ".join(f"[{i}](../{group['folder']}/{case}/{quote(pic)})"
                             for i, pic in enumerate(images, 1))
            lines.append(f"| {name} | {ids} | {case} | {links} | [{kind}]({file}) |")
    if failed:
        lines.extend(["", "## 保留的首轮失败", "",
                      ("首轮索引不采用复跑结果，失败脚本整组不计入上表。原始回执可查各项结果。"
                       if report.get("unresolved") else
                       "复跑时重新执行相应脚本的全部用例。原始失败不从记录中移除。"), ""])
        for suite, cases in failed.items():
            source = f"../{report['run']}/{suite}/workbench.json"
            lines.append(f"- [{suite}]({source})　" + "、".join(cases))
    lines.extend(["", f"主程序 SHA-256　{report['gui']}", ""])
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run", required=True)
    parser.add_argument("--summary", required=True)
    parser.add_argument("--gui", required=True)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--replay", action="append", default=[])
    mode.add_argument("--first-only", action="store_true",
                      help="Keep failures unresolved, indexing only completely successful suites")
    parser.add_argument("--out", required=True, help="New directory name under evidence/")
    args = parser.parse_args()
    destination = directory(args.out)
    check(not destination.exists(), "Choose a new output directory")
    result = inventory(args.run, args.summary, args.gui, replacements(args.replay), first_only=args.first_only)
    page = markdown(result)
    content = (json.dumps(result, ensure_ascii=False, indent=2) + "\n").encode()
    destination.mkdir()
    with (destination / "ledger.json").open("xb") as f:
        f.write(content)
    with (destination / "index.md").open("xb") as f:
        f.write(page.encode())
    print(result["total"], "first_failures", result["first_failures"])
    print("ledger.json", hashlib.sha256(content).hexdigest())
    print("index.md", hashlib.sha256(page.encode()).hexdigest())


if __name__ == "__main__":
    main()
