"""Edit disposable ordinary archives. Verify failure atomicity and extracted bytes."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

from fixture_cli import CANDIDATE, OUT, inventory, require, sha

A, B, C = "报告 1.txt", "keep.txt", "third.txt"
X, Y = "修订 1.txt", "notes.txt"


def signature(path):
    info = path.stat()
    return info.st_ino, info.st_size, info.st_mtime_ns, sha(path)


def exercise(root, exe, fmt, rows):
    profile = root / "profile"
    profile.mkdir()
    env = {**os.environ, **{k: str(profile) for k in
                           ("APPDATA", "LOCALAPPDATA", "USERPROFILE", "TMP", "TEMP")}}
    src = root / "资料"
    src.mkdir()
    expected = {A: b"draft", B: b"unchanged", C: b"remove"}
    for name, value in expected.items():
        (src / name).write_bytes(value)
    source = inventory(src)
    work = root / "package"
    work.mkdir()
    target = work / ("测试 包." + fmt)
    failed = []

    def invoke(label, action, *args, reject=False):
        initial = signature(target) if target.exists() else None
        p = subprocess.run([exe, action, target, *args], cwd=src, env=env, input=b"",
                           capture_output=True, timeout=45, creationflags=subprocess.CREATE_NO_WINDOW)
        final = signature(target) if target.exists() else None
        item = dict(label=label, command=action, format=fmt, code=p.returncode,
                    unchanged=initial == final, digest=final[-1] if final else None)
        rows.append(item)
        intact = (inventory(src) == source and set(work.iterdir()) == {target})
        if reject:
            item["passed"] = (p.returncode == 1 and initial == final and bool(p.stderr.strip())
                              and not p.stdout.strip() and intact)
        else:
            item["passed"] = (p.returncode == 0 and intact and final is not None
                              and (action not in ("list", "test", "extract") or initial == final))
        if not item["passed"]:
            failed.append(label)
            if not reject:
                raise ValueError(f"Unexpected result for {fmt} {label}")
        return None if reject else json.loads(p.stdout)

    def check(label):
        listing = invoke(label + "-list", "list")["entries"]
        require(sorted(e["name"] for e in listing) == sorted(expected), "Wrong member inventory")
        require(invoke(label + "-test", "test")["valid"] is True, "Not valid")
        out = root / label
        invoke(label + "-extract", "extract", out)
        require({item.name: item.read_bytes() for item in out.iterdir()} == expected, "Wrong bytes")
        if fmt == "zip":
            with zipfile.ZipFile(target) as z:
                require(z.testzip() is None and sorted(z.namelist()) == sorted(expected)
                        and all(z.read(k) == v for k, v in expected.items()), "Independent ZIP mismatch")
        rows[-1]["verified"] = sorted(expected)

    invoke("initial", "create", A, B, C)
    check("created")
    master = root / ("baseline." + fmt)
    shutil.copyfile(target, master)
    for label, action, args in (
            ("no-members", "delete", []),
            ("partial-delete", "delete", [A, "missing.txt"]),
            ("odd-rename", "rename", [A, X, B]),
            ("partial-rename", "rename", [A, X, "missing.txt", Y]),
            ("occupied", "rename", [A, B]),
            ("duplicate-target", "rename", [A, X, B, X]),
            ("duplicate-source", "rename", [A, X, A, Y]),
            ("bad-add", "add", [C, "missing.txt"]),
            ("self-add", "add", [target]),
            ("create-existing", "create", [C])):
        invoke(label, action, *args, reject=True)
        if not rows[-1]["passed"]:
            # Each negative case gets the exact original bytes, even after a failed assertion.
            shutil.copyfile(master, target)
    check("rejected")
    invoke("pair", "rename", A, X, C, Y)
    expected[X], expected[Y] = expected.pop(A), expected.pop(C)
    check("renamed")
    invoke("remove", "delete", X, Y)
    expected.pop(X)
    expected.pop(Y)
    check("deleted")
    (src / A).write_bytes(b"new file")
    (src / B).write_bytes(b"new revision")
    source = inventory(src)
    invoke("append-update", "add", A, B)
    expected.update({A: b"new file", B: b"new revision"})
    check("updated")
    require(not failed, "Invalid edits: " + ", ".join(failed))


def main():
    require(os.name == "nt" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.environ.get("RUNNER_ARCH") == "X64" and os.environ.get("QING_ZIP_ISOLATED") == "1",
            "Expected disposable x64 Windows runner")
    manifest = CANDIDATE / "build.json"
    build = json.loads(manifest.read_bytes())
    package = CANDIDATE / ("qing-zip-" + build["version"] + "-portable")
    require({k: v[1] for k, v in inventory(package).items()} == build["files"], "Unpinned kit")
    exe = package / "qzip.exe"
    rows, failed = [], {}
    for fmt in ("zip", "7z", "tar"):
        with tempfile.TemporaryDirectory(prefix="qing-edits-") as scratch:
            try:
                exercise(Path(scratch), exe, fmt, rows)
            except (ValueError, OSError, KeyError, subprocess.TimeoutExpired) as exc:
                failed[fmt] = str(exc)[:200]
    OUT.mkdir(parents=True, exist_ok=True)
    report = dict(manifest=sha(manifest), cli=sha(exe), cases=rows, failures=failed)
    (OUT / "edits.json").write_text(json.dumps(report, indent=2), encoding="utf8")
    require(not failed, str(failed))


if __name__ == "__main__":
    main()
