"""Offline CLI contract for the pinned 0.18.0 and candidate x64 packages."""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import zlib

from benchmark import binding
from host import SCRIPTS, digest, environment, require, temporary_data
from native_images import LEGACY_IMAGES, native_helpers
from paired_ui import build_binding
from stage_release import verify_release
from verify import validate_package


# P06 is absent in the native version. Compare the complete help of each
# pinned package. Reconstruct each approved change independently of the digest.
USAGE_SHA256 = {
    "baseline": "ae36a7350f006e85342e958543735204d32fe8e6f3ee79ab91697d28e50d6c55",
    "ab25": "39d4cd98a7a4047dfddc4a5755da0ed1aba8cac4014ada6f20701ed979a7886a",
    "candidate": "a87893f72914ad89a70267d06058b91ae38af586e4c3b70d0a1b0db22764fd77",
    "before_scope_note": "cc9078ec073621089d34edbbc985448b0406514cb20d61782e631b5bec243976",
    "before_limit_note": "1268e53908d4e1d049919130e6067e1c6308b4d2564fdb4252f4e3631dd33bd0",
}
HELP_CASES = ("default", "help-long", "help-short", "unknown")
CASES = HELP_CASES + (
    "option", "value", "number", "arity", "file", "selected", "batch-order",
    "stdin", "request", "request-first", "syntax", "request-type", "operation", "empty-batch",
)


def reviewed_help(usage, command, version):
    for role, text in usage.items():
        key = "ab25" if role == "candidate" and command == "obz" else role
        if key == "candidate" and version < (0, 20, 14):
            key = "before_scope_note" if version >= (0, 20, 11) else "before_limit_note"
        require(hashlib.sha256(text.encode()).hexdigest() == USAGE_SHA256[key],
                f"Unreviewed {role} usage text")
    old = usage["baseline"].splitlines(keepends=True)
    removed = old.pop(16).encode()
    require(len(removed) == 70 and hashlib.sha256(removed).hexdigest()
            == "08356e8d236c0007b89cd32772f74d039414308579f024f240e06270f80b31aa",
            "Unexpected help entry changed")
    expected = "".join(old).replace("obz ", command + " ")
    if command == "qzip" and version >= (0, 20, 11):
        expected = expected.replace("(otherwise read JSON from stdin)",
                                    "(otherwise read JSON from stdin, up to 16 MiB)")
    if command == "qzip" and version >= (0, 20, 14):
        old_options = ("         --volume BYTES, --codepage N, --overwrite error|skip|rename|overwrite,\n"
                       "         --store, --include ENTRY (repeatable); -- ends option parsing.\n")
        require(expected.endswith(old_options), "Unexpected old switches")
        expected = (expected.removesuffix(old_options)
                    + "  --volume BYTES, --codepage N, --store. Use -- to end option parsing.\n"
                    + "  extract: --smart, --overwrite error|skip|rename|overwrite (once, default error)\n"
                    + "  extract and salvage-zip: --include ENTRY (repeatable)\n"
                    + "  add updates matching entries. It does not accept --overwrite or --include.\n")
    require(expected == usage["candidate"], "Further help differences")


def fixtures(work):
    name, other, empty = "样本 甲.txt", "--校验 乙.txt", "空文档.txt"
    data, more = "青压缩 离线核对\r\n第二行\n".encode(), "另一个文件。\n".encode()
    request = {"operation": "checksum", "path": name, "hashes": ["sha256", "CRC32"]}
    payload = json.dumps(request, ensure_ascii=False).encode()
    file, bad = "校验 请求.json", "错误 请求.json"
    for path, raw in ((name, data), (other, more), (empty, b""),
                      (file, payload), (bad, b'{"operation":42}')):
        with (work / path).open("xb") as stream:
            stream.write(raw)

    def selected(path, raw):
        return dict(path=path, size=len(raw), hashes={
            "SHA256": hashlib.sha256(raw).hexdigest(), "CRC32": f"{zlib.crc32(raw):08x}"})

    first = selected(name, data)
    default = dict(path=name, size=len(data), sha256=first["hashes"]["SHA256"],
                   crc32=first["hashes"]["CRC32"], md5=hashlib.md5(data, usedforsecurity=False).hexdigest(),
                   sha1=hashlib.sha1(data, usedforsecurity=False).hexdigest())
    # The second name starts with --. If literal parsing is lost after
    # the separator, it becomes an option. Include a repeated path, in order.
    batch = dict(checksums=[selected(other, more), first, selected(empty, b""), selected(other, more)])
    options = ("--hash", "sha256", "--hash", "CRC32", "--")
    # None expects help, a dict expects one JSON document, a string expects stderr.
    return (
        ("default", (), b"", None),
        ("help-long", ("--help",), b"", None),
        ("help-short", ("-h",), b"", None),
        ("unknown", ("no-such-command",), b"", "unknown command no-such-command"),
        ("option", ("checksum", name, "--bad"), b"", "unknown option --bad"),
        ("value", ("checksum", name, "--hash"), b"", "--hash requires a value"),
        ("number", ("checksum", name, "--threads", "many"), b"", "invalid threads"),
        ("arity", ("checksum",), b"", "archive path required"),
        ("file", ("checksum", name), b"", default),
        ("selected", ("checksum", *options, name), b"", first),
        ("batch-order", ("checksum", *options, other, name, empty, other), b"", batch),
        ("stdin", ("json",), payload, first),
        ("request", ("json", file), b"", first),
        ("request-first", ("json", file), b'{"operation":"unrecognized"}', first),
        ("syntax", ("json",), b'{"operation":', "invalid request: "),
        ("request-type", ("json", bad), payload, "invalid request: "),
        ("operation", ("json",), '{"operation":"未知操作"}'.encode(), "unknown operation 未知操作"),
        ("empty-batch", ("json",), b'{"operation":"checksum-files","inputs":[]}',
         "checksum requires one or more files"),
    )


def verify(proc, expected, usage, command):
    out, err = proc.stdout.decode("utf-8"), proc.stderr.decode("utf-8")
    if isinstance(expected, str):
        require(proc.returncode == 1 and not out, "Expected exit 1 and empty stdout")
        prefix = "error: " + expected
        if expected == "invalid request: ":
            require(err.startswith(prefix) and err.endswith("\n") and err[len(prefix):].strip(),
                    "Expected a JSON diagnostic on stderr")
        else:
            extra = "\n" + usage if expected.startswith("unknown command ") else ""
            require(err == prefix + extra + "\n", "Wrong stderr diagnostic")
    else:
        require(proc.returncode == 0 and not err, "Expected exit 0 and empty stderr")
        if expected is None:
            require(out == usage and out.startswith(f"{command} - qing-zip native toolkit\n\nUSAGE:\n")
                    and f"{command} checksum " in out and f"{command} json [request.json]" in out
                    and out.endswith("\n"), "Help text differs or is incomplete")
        else:
            require(out.endswith("\n") and json.loads(out) == expected, "Wrong JSON result")


def compare(root, tools, report, *, version):
    work = root / "普通 校验"
    work.mkdir()
    cases = fixtures(work)
    require(tuple(row[0] for row in cases) == CASES, "CLI cases changed, duplicated or reordered")
    envs = {role: environment(root / "profiles" / role, False, None) for role in tools}
    usage = {}

    def snapshot():
        return {p.name: (p.stat().st_ino, p.stat().st_mtime_ns, p.stat().st_size, digest(p))
                for p in work.iterdir()}

    before = snapshot()
    report.update(inputs={k: v[-1] for k, v in before.items()}, cases={})
    for name, args, payload, expected in cases:
        row = report["cases"][name] = dict(passed=False, expect_exit=int(isinstance(expected, str)))
        for role, exe in tools.items():
            proc = subprocess.run([exe, *args], cwd=work, env=envs[role], input=payload,
                                  timeout=30, capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW)
            row[role] = dict(exit_code=proc.returncode,
                             stdout_sha256=hashlib.sha256(proc.stdout).hexdigest(),
                             stderr_sha256=hashlib.sha256(proc.stderr).hexdigest(),
                             stdout_bytes=len(proc.stdout), stderr_bytes=len(proc.stderr))
            require(snapshot() == before, f"{role} {name} changed the inputs or working directory")
            if name == "default":
                usage[role] = proc.stdout.decode("utf-8", errors="replace")
            try:
                verify(proc, expected, usage[role], exe.stem)
            except (RuntimeError, ValueError) as error:
                row.setdefault("errors", {})[role] = dict(
                    detail=str(error), stdout=proc.stdout[:256].decode("utf-8", errors="replace"),
                    stderr=proc.stderr[:256].decode("utf-8", errors="replace"),
                )
        row["identical"] = row["baseline"] == row["candidate"]
        if name == "default":
            reviewed_help(usage, tools["candidate"].stem, version)
        # verify() checks the entire output against that package's help,
        # including the exact diagnostic and separator on the error path.
        row["expected_help_difference"] = name in HELP_CASES
        row["passed"] = row["identical"] == (name not in HELP_CASES) and "errors" not in row
        print(name, "passed" if row["passed"] else "failed", flush=True)
    report.update(inputs_unchanged=True, pairs=len(cases), help=USAGE_SHA256)
    require(tuple(report["cases"]) == CASES, "Incomplete CLI comparison")
    return len(report["cases"]) == len(cases) and all(r["passed"] for r in report["cases"].values())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("release", "candidate", "out"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--pin", required=True, help="Trusted candidate build.json SHA-256")
    args = parser.parse_args()
    evidence = (SCRIPTS.parent / "evidence").resolve(strict=True)
    scratch = Path(os.environ["TEMP"]).resolve(strict=True)
    out = args.out.resolve()
    require(scratch.is_relative_to(evidence) and out.is_relative_to(evidence), "Use isolated evidence paths")
    tempfile.tempdir = str(scratch)
    release, candidate = args.release.resolve(strict=True), args.candidate.resolve(strict=True)
    require(not any(path.is_relative_to(package) for path in (scratch, out)
                    for package in (release, candidate.parent)), "Keep test data outside packages")
    helpers = native_helpers(args.pin)
    tools = dict(baseline=release / "release" / LEGACY_IMAGES.cli, candidate=candidate.with_name(helpers.cli))

    def bindings():
        expected = verify_release(release)
        require(candidate.name == "qing-zip.exe" and digest(candidate.parent.parent / "build.json") == args.pin,
                "Unpinned candidate")
        build = build_binding(candidate, False)
        versions = {role: binding(path, gui=False) for role, path in tools.items()}
        validate_package(versions["baseline"], expected, LEGACY_IMAGES.cli)
        require(versions["candidate"]["sha256"] == build["package"][helpers.cli], "Wrong CLI image")
        require(build["build_json_sha256"] == args.pin and build["package"] == versions["candidate"]["package"],
                "Candidate CLI package changed")
        return dict(release=expected["sha256"], manifest=args.pin, script=digest(Path(__file__)),
                    baseline=versions["baseline"]["sha256"], candidate=versions["candidate"]["sha256"])

    report = dict(complete=False, started=datetime.now(timezone.utc).isoformat(), bindings=bindings())
    out.mkdir(parents=True, exist_ok=False)
    try:
        with temporary_data() as root:
            require(root.parent == scratch, "Unexpected test directory")
            record = json.loads((candidate.parent.parent / "build.json").read_bytes())
            version = tuple(map(int, record["version"].split("-")[0].split("+")[0].split(".")))
            passed = compare(root, tools, report, version=version)
        require(bindings() == report["bindings"], "Build or driver changed during comparison")
        report["complete"] = passed
    finally:
        report["finished"] = datetime.now(timezone.utc).isoformat()
        with (out / "receipt.json").open("x", encoding="utf-8") as stream:
            json.dump(report, stream, ensure_ascii=False, indent=2)
    return 0 if report["complete"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
