"""Check that unsupported CLI scope switches cannot broaden a write."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import zipfile

from fixture_cli import CANDIDATE, OUT, inventory, require, sha


def scenario(exe, root, action, flags):
    source = root / "samples"
    source.mkdir()
    (source / "report.txt").write_bytes(b"revised")
    (source / "other.txt").write_bytes(b"not selected")
    target = root / "share.zip"
    dest = root / "chosen"
    if action != "create":
        with zipfile.ZipFile(target, "x") as z:
            z.writestr("report.txt", b"old")
            z.writestr("keep.txt", b"unrelated")
    if action == "extract" and "--overwrite" in flags:
        dest.mkdir()
        (dest / "report.txt").write_bytes(b"existing")
    before = inventory(root)
    profile = root.parent / (root.name + "-profile")
    profile.mkdir()
    env = {**os.environ, **{k: str(profile) for k in
                           ("APPDATA", "LOCALAPPDATA", "TEMP", "TMP", "USERPROFILE")}}
    args = [exe, action, target]
    if action in ("create", "add"):
        args.append(source if "--include" in flags else source / "report.txt")
    elif action == "extract":
        args.append(dest)
    elif action == "delete":
        args.append("report.txt")
    if action != "json-extract":
        args.extend(flags)
    payload = None
    if action == "json-extract":
        args = [exe, "json"]
        payload = json.dumps(dict(operation="extract", path=str(target), dest=str(dest),
                                  **flags)).encode()
    if action == "json":
        args = [exe, "json"]
        payload = json.dumps(dict(operation="add", path=str(target), inputs=[str(source / "report.txt")],
                                  options=flags)).encode()
    p = subprocess.run(args, cwd=root, env=env, capture_output=True, input=payload or b"",
                       timeout=30, creationflags=subprocess.CREATE_NO_WINDOW)
    after = inventory(root)
    result = dict(action=action, flags=flags, code=p.returncode, unchanged=before == after,
                  stderr=bool(p.stderr.strip()), stdout=bool(p.stdout.strip()))
    if target.exists():
        with zipfile.ZipFile(target) as z:
            result["members"] = z.namelist()
            result["prior_kept"] = "report.txt" in z.namelist() and z.read("report.txt") == b"old"
    result["created"] = sorted(set(after) - set(before))
    if action == "json-extract" or (action == "extract" and "--name" in flags):
        result["member_help"] = (b"--include" in p.stderr or b"selected" in p.stderr)
    if ((action == "extract" and flags == ["--include", "report.txt"])
            or (action == "json-extract" and flags == {"options": {"selected": ["report.txt"]}})):
        result["passed"] = (p.returncode == 0 and (dest/"report.txt").read_bytes() == b"old"
                            and set(after)-set(before) == {"chosen/report.txt"}
                            and all(after[k] == v for k, v in before.items()))
    elif action == "add" and not flags:
        with zipfile.ZipFile(target) as z:
            result["passed"] = (p.returncode == 0 and sorted(z.namelist()) == ["keep.txt", "report.txt"]
                                and z.read("report.txt") == b"revised" and z.read("keep.txt") == b"unrelated")
    elif action == "extract" and flags == ["--overwrite", "skip"]:
        result["passed"] = (p.returncode == 0 and (dest / "keep.txt").read_bytes() == b"unrelated"
                            and all(after[k] == v for k, v in before.items()))
    else:
        result["passed"] = p.returncode == 1 and before == after and result["stderr"] and not result["stdout"]
    if result["code"] != 0 and "member_help" in result:
        result["passed"] &= result["member_help"]
    return result


def main():
    require(os.name == "nt" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.environ.get("RUNNER_ARCH") == "X64" and os.environ.get("QING_ZIP_ISOLATED") == "1",
            "Expected disposable x64 Windows runner")
    manifest = CANDIDATE / "build.json"
    build = json.loads(manifest.read_bytes())
    package = CANDIDATE / ("qing-zip-" + build["version"] + "-portable")
    require({k: v[1] for k, v in inventory(package).items()} == build["files"], "Unpinned kit")
    exe = package / "qzip.exe"
    plan = [(action, ["--include", "report.txt"]) for action in ("extract", "create", "add", "delete")]
    plan += [("add", ["--overwrite", policy]) for policy in ("skip", "error", "rename")]
    plan += [("extract", flags) for flags in (["--include", ""], ["--include", "missing.txt"],
                                              ["--include", "report.txt", "--include", "missing.txt"])]
    plan += [("add", []), ("add", ["--smart"]), ("create", ["--overwrite", "overwrite"]),
             ("extract", ["--overwrite", "skip"]), ("extract", ["--overwrite", "unknown"]),
             ("extract", ["--overwrite", "skip", "--overwrite", "overwrite"]),
             ("extract", ["--include", "report.txt", "--include", ""])]
    plan += [("json", {"overwrite": "skip"}), ("json", {"selected": ["other.txt"]})]
    plan += [("extract", ["--name", "report.txt"]),
             ("extract", ["--name", "report.txt", "--include", "keep.txt"]),
             ("json-extract", {"name": "report.txt"}),
             ("json-extract", {"inputs": ["report.txt"]}),
             ("json-extract", {"inputs": ["report.txt"], "options": {"selected": ["keep.txt"]}}),
             ("json-extract", {"options": {"include": ["report.txt"]}}),
             ("json-extract", {"options": {"selected": [""]}}),
             ("json-extract", {"options": {"selected": ["report.txt", ""]}}),
             ("json-extract", {"options": {"selected": ["report.txt"]}})]
    cases = []
    with tempfile.TemporaryDirectory(prefix="qing-scope-") as scratch:
        for i, (action, flags) in enumerate(plan):
            root = Path(scratch) / str(i)
            root.mkdir()
            cases.append(scenario(exe, root, action, flags))
    OUT.mkdir(parents=True, exist_ok=True)
    report = dict(manifest=sha(manifest), cli=sha(exe), cases=cases)
    (OUT / "scope.json").write_text(json.dumps(report, indent=2), encoding="utf8")
    require(all(row["passed"] for row in cases), "Unexpected scope or result for CLI switch")


if __name__ == "__main__":
    main()
