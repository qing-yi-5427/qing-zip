"""Bidirectional ordinary-file compatibility for two pinned x64 Release packages.

The reference readers are Windows tar, a separate 7-Zip and Python's zipfile.
Never run a self-extracting file. No stream, shell, password, installation,
overwrite, missing-volume, transaction, external editor or registry scenarios.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import runpy
import subprocess
import tarfile
import zipfile

from benchmark import binding
from host import SCRIPTS, digest, environment, require, temporary_data
from native_images import LEGACY_IMAGES, native_helpers
from paired_ui import build_binding
from stage_release import verify_release
from verify import validate_package

REFERENCE = SCRIPTS / "check-release-compatibility.py"
LEGACY = runpy.run_path(str(REFERENCE))
manifest = LEGACY["manifest"]
FORMATS = {
    "zip": "zip", "7z": "7z", "tar": "tar", "tgz": "tar.gz", "txz": "tar.xz",
    "tbz2": "tar.bz2", "tzst": "tar.zst", "split-zip": "zip", "split-7z": "7z",
}
STEPS = ("list", "test", "extract", "selected")


def stamp(file):
    info = file.stat()
    return [info.st_ino, info.st_size, info.st_mtime_ns, digest(file)]


def members(archive, split):
    if not split:
        return [archive]
    parts = sorted(archive.parent.glob(archive.name + ".[0-9][0-9][0-9]"))
    require(len(parts) >= 2 and not archive.exists()
            and all(p.name == f"{archive.name}.{n:03d}" for n, p in enumerate(parts, 1)),
            "Incomplete volume set")
    return parts


class Trial:
    def __init__(self, root, tools, report):
        self.root, self.tools, self.report = root, tools, report
        self.envs = {role: environment(root / "profiles" / role, False, None) for role in tools}
        self.src, self.package, self.expected = LEGACY["source_tree"](root)
        self.selected = f"sample/second/{LEGACY['system_tar_names']()[1]}.txt"
        self.filtered = {self.selected: self.expected[self.selected],
                         "sample": None, "sample/second": None}
        report.update(expected=self.expected, selected=self.filtered, cases={})

    def run(self, role, work, *args):
        require(work.is_relative_to(self.root) and work.resolve(strict=True) == work,
                "Unexpected test working directory")
        proc = subprocess.run([self.tools[role], *map(str, args)], cwd=work,
                              env=self.envs[role], capture_output=True,
                              stdin=subprocess.DEVNULL, timeout=75,
                              creationflags=subprocess.CREATE_NO_WINDOW)
        self.calls.append([role, str(args[0]), proc.returncode])
        require(proc.returncode == 0,
                f"{role} {args[0]} failed ({proc.returncode}): {proc.stderr.decode(errors='replace')[:240]}")
        return proc.stdout

    def make(self, work, fmt, writer):
        suffix = FORMATS[fmt]
        path = work / ("sample." + suffix)
        split = fmt.startswith("split-")
        if writer in ("baseline", "candidate"):
            kind = fmt.removeprefix("split-")
            extra = ["--volume", "65536"] if split else []
            json.loads(self.run(writer, work, "create", path, self.package, "--format", kind, *extra))
        elif split or fmt in ("zip", "7z"):
            extra = ["-v65536b"] if split else []
            self.run("seven", self.src, "a", "-t" + suffix, "-bd", "-bb0",
                     *extra, path, self.package.name)
        elif fmt in ("txz", "tbz2"):
            with tarfile.open(path, "w:" + suffix.rsplit(".", 1)[1],
                              format=tarfile.PAX_FORMAT) as writer_tar:
                writer_tar.add(self.package, arcname=self.package.name)
        else:
            options = {"tgz": ["-z"], "tzst": ["--zstd"], "tar": []}
            self.run("tar", work, *options[fmt], "-cf", path, "-C", self.src, self.package.name)
        files = members(path, split)
        require(set(work.iterdir()) == set(files), "Unexpected output from writer")
        return files

    def verify_native(self, work, role, archive):
        rows = json.loads(self.run(role, work, "list", archive))["entries"]
        listing = sorted(e["name"].replace("\\", "/").removeprefix("./")
                         for e in rows if not e["is_dir"])
        require(listing == sorted(k for k, v in self.expected.items() if v is not None),
                "Incorrect file listing")
        require(json.loads(self.run(role, work, "test", archive))["valid"] is True,
                "Integrity check did not succeed")
        for mode, expected, extra in (("all", self.expected, []),
                                      ("part", self.filtered, ["--include", self.selected])):
            dest = work / (role + "-" + mode)
            require(not dest.exists(), "Refusing to overwrite a destination")
            json.loads(self.run(role, work, "extract", archive, dest, *extra))
            require(manifest(dest) == expected, f"{mode} {role} directory or byte mismatch")
        return STEPS

    def verify_independent(self, work, fmt, archive):
        result = []
        if not fmt.startswith("split-"):
            dest = work / "libarchive"
            dest.mkdir()
            self.run("tar", work, "-xf", archive, "-C", dest)
            require(manifest(dest) == self.expected, "Windows tar directory or byte mismatch")
            result.append("Windows tar")
        if fmt in ("7z", "zip", "tar", "split-zip", "split-7z"):
            dest = work / "independent"
            require(not dest.exists(), "Refusing to overwrite a destination")
            self.run("seven", work, "x", "-bb0", "-bd", "-o" + str(dest), archive)
            require(manifest(dest) == self.expected, "7-Zip directory or byte mismatch")
            result.append("7-Zip")
        if fmt == "zip":
            with zipfile.ZipFile(archive) as z:
                require(z.testzip() is None, "Python CRC check failed")
            result.append("Python CRC")
        require(result, "No independent reader")
        return result

    def case(self, fmt, writer):
        label = writer + "-" + fmt
        self.calls = []
        row = self.report["cases"][label] = dict(passed=False, calls=self.calls)
        work = self.root / label
        work.mkdir()
        try:
            files = self.make(work, fmt, writer)
            row["original"] = {p.name: stamp(p) for p in files}
            row["readers"] = {}
            for role in ("baseline", "candidate"):
                row["readers"][role] = self.verify_native(work, role, files[0])
            row["independent"] = self.verify_independent(work, fmt, files[0])
            require({p.name: stamp(p) for p in files} == row["original"]
                    and manifest(self.src) == self.expected, "Inputs or archive changed")
            row.update(unchanged=True, passed=True)
        except (RuntimeError, ValueError, OSError, subprocess.TimeoutExpired, AssertionError) as error:
            row["error"] = str(error).replace(str(self.root), "<test>")
        print(label, "passed" if row["passed"] else row.get("error", "failed"), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("release", "candidate", "seven", "out"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--pin", required=True, help="Trusted candidate build.json SHA-256")
    args = parser.parse_args()
    candidate = args.candidate.resolve(strict=True)
    release = args.release.resolve(strict=True)
    seven = args.seven.resolve(strict=True)
    tar = (Path(os.environ["SystemRoot"]) / "System32/tar.exe").resolve(strict=True)
    expected = verify_release(release)
    require(candidate.name == "qing-zip.exe" and seven.name.lower() == "7z.exe"
            and digest(candidate.parent.parent / "build.json") == args.pin, "Unpinned candidate")
    helpers = native_helpers(args.pin)
    tools = dict(baseline=release / "release" / LEGACY_IMAGES.cli, candidate=candidate.with_name(helpers.cli),
                 tar=tar, seven=seven)
    require(all(not seven.is_relative_to(tools[k].parent) for k in ("baseline", "candidate")),
            "Provide an independent 7-Zip installation")

    def binding_data():
        pack = build_binding(candidate, False)
        require(pack["build_json_sha256"] == args.pin, "Candidate build changed")
        versions = {role: binding(tools[role], gui=False) for role in ("baseline", "candidate")}
        validate_package(versions["baseline"], expected, LEGACY_IMAGES.cli)
        require(versions["candidate"]["sha256"] == pack["package"][helpers.cli], "Wrong CLI image")
        require(pack["package"] == versions["candidate"]["package"], "Mismatched portable CLI")
        return dict(baseline=versions["baseline"]["sha256"], candidate=versions["candidate"]["sha256"],
                    seven=digest(seven), seven_dll=digest(seven.with_suffix(".dll")), tar=digest(tar),
                    script=digest(Path(__file__)), source_tree=digest(REFERENCE),
                    helpers=digest(SCRIPTS / "check-archive-interop.py"))

    report = dict(complete=False, started=datetime.now(timezone.utc).isoformat(),
                  manifest=args.pin, bindings=binding_data())
    args.out.mkdir(parents=True, exist_ok=False)
    try:
        with temporary_data() as root:
            require(root.is_relative_to(SCRIPTS.parent / "evidence"), "Use the isolated TEMP area")
            driver = Trial(root, tools, report)
            for kind in FORMATS:
                for role in ("external", "baseline", "candidate"):
                    driver.case(kind, role)
        require(binding_data() == report["bindings"], "Build or reference tool changed")
        report["complete"] = (len(report["cases"]) == 3 * len(FORMATS)
                              and all(row["passed"] for row in report["cases"].values()))
    finally:
        report["finished"] = datetime.now(timezone.utc).isoformat()
        (args.out / "receipt.json").write_text(json.dumps(report, ensure_ascii=False, indent=2),
                                               encoding="utf-8")
    return 0 if report["complete"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
