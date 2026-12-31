"""Prepare and build isolated x64 CLI variants from one reviewed release.

No application is launched. Never reuse an application target or change the
product profile. Compare binaries only inside a staged, verified runtime.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
from io import BytesIO
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib

from benchmark import binding
from host import SCRIPTS, digest, require
from native_images import CURRENT

sys.path.insert(0, str(SCRIPTS))
from audit_pe_security import hardened_issues, imports, inspect, needs_private_runtime
from native_build import BANNED_DLLS, ROOT, TARGET, check_hardening

SOURCE_PATHS = ("qzip-rs", "native/release.toml", "runtime/nanazip/provenance.json")
PROFILES = {
    "base": {},
    "unit": {"codegen-units": 1},
    "full": {"codegen-units": 1, "lto": "fat"},
    "size": {"codegen-units": 1, "lto": "fat", "qzip": "s"},
    "tiny": {"codegen-units": 1, "lto": "fat", "qzip": "z"},
}
DEFAULT = {"opt-level": 3, "lto": "thin", "codegen-units": 8, "strip": "debuginfo"}


def stamp():
    return datetime.now(timezone.utc).isoformat()


def save(path, data):
    with path.open("x", encoding="utf8") as out:
        json.dump(data, out, indent=2, ensure_ascii=False)


def read(path):
    return json.loads(path.read_bytes())


def check_root(path):
    root = path.resolve()
    require(root == path.absolute() and root.name == "cli-variants" and
            root.parent.parent == ROOT / "evidence" and root.parent.name.startswith("local-")
            and root.parent.is_dir(), "Use a dedicated evidence/local-*/cli-variants directory")
    return root


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def source(commit):
    require(re.fullmatch("[0-9a-f]{40}", commit), "Use the release's full commit")
    raw = git("archive", "--format=tar", commit, "--", *SOURCE_PATHS)
    # Do not extract links, special records, named streams or unreviewed trees.
    contents = {}
    with tarfile.open(fileobj=BytesIO(raw), mode="r:") as archive:
        for item in archive:
            if item.isdir():
                continue
            path = Path(item.name)
            require(item.isfile() and not path.is_absolute() and ".." not in path.parts
                    and ":" not in item.name and path.as_posix() == item.name
                    and (item.name.startswith("qzip-rs/") or item.name in SOURCE_PATHS)
                    and item.name not in contents, "Unexpected source item")
            contents[item.name] = archive.extractfile(item).read()
    return contents


def hashes(files):
    return {k: hashlib.sha256(v).hexdigest() for k, v in files.items()}


def inspect_release(manifest, expected):
    require(manifest.is_relative_to(ROOT / "dist") and manifest.name == "build.json"
            and digest(manifest) == expected, "Release receipt changed")
    record = read(manifest)
    require(not record["dirty"] and not record["reused_existing_binaries"]
            and record["start_commit"] == record["end_commit"] and record["target"] == TARGET
            and record["rustflags"] == check_hardening(), "Expected a fresh hardened release")
    launch = manifest.parent / f"qing-zip-{record['version']}-portable" / "qzip.exe"
    CURRENT.check(record["files"])
    actual = binding(launch, gui=False)
    names = {name: h for name, h in record["files"].items()
             if name.startswith("runtime/") or name in CURRENT.images}
    require(actual["package"] == names and names[CURRENT.cli] == actual["sha256"] and
            record["provenance"]["images"] == {k: names[k] for k in CURRENT.images},
            "Portable mismatch")
    return record, actual


def tools():
    return {k: subprocess.check_output([k, "-Vv"], encoding="utf8").strip()
            for k in ("cargo", "rustc")}


def prepare(root, manifest, checksum):
    record, release = inspect_release(manifest, checksum)
    commit = record["start_commit"]
    inputs = source(commit)
    files = hashes(inputs)
    for name in ("qzip-rs/Cargo.lock", "qzip-rs/Cargo.toml", "native/release.toml"):
        require(files[name] == record["inputs"][name], "Source differs from released " + name)
    config = tomllib.loads(inputs["native/release.toml"].decode())
    require(config["target"][TARGET]["rustflags"] == record["rustflags"]
            and config["profile"]["release"] == DEFAULT, "Review changed release settings")
    meta = tomllib.loads(inputs["qzip-rs/Cargo.toml"].decode())["package"]
    require(meta["name"] == "qzip-rs" and meta["version"], "Missing CLI package version")
    root.mkdir(exist_ok=False)
    for name, data in inputs.items():
        dest = root / "src" / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        with dest.open("xb") as f:
            f.write(data)
    plan = dict(commit=commit, files=files, receipt=manifest.relative_to(ROOT).as_posix(),
                receipt_sha256=checksum, release=release, version=record["version"],
                cli_version=meta["version"], rustflags=record["rustflags"], tools=tools())
    save(root / "plan.json", plan)
    print("CLI source prepared", commit, meta["version"], len(inputs), "files")


def confirm(root):
    plan = read(root / "plan.json")
    record, release = inspect_release(ROOT / plan["receipt"], plan["receipt_sha256"])
    require(release == plan["release"] and plan["commit"] == record["start_commit"]
            and plan["rustflags"] == record["rustflags"] and plan["version"] == record["version"],
            "Release changed")
    inputs = root / "src"
    actual = {p.relative_to(inputs).as_posix(): digest(p) for p in inputs.rglob("*") if p.is_file()}
    require(actual == plan["files"] == hashes(source(plan["commit"])), "Source snapshot changed")
    meta = tomllib.loads((inputs / "qzip-rs/Cargo.toml").read_text(encoding="utf8"))["package"]
    require(meta["name"] == "qzip-rs" and meta["version"] == plan["cli_version"],
            "CLI version changed")
    require(plan["tools"] == tools(), "Toolchain changed")
    return plan


def override(name):
    extra = PROFILES[name]
    if not extra:
        return ""
    parts = ["[profile.release]"]
    for field, value in extra.items():
        if field != "qzip":
            parts.append(f"{field} = {json.dumps(value)}")
    if "qzip" in extra:
        parts += ["", '[profile.release.package."qzip-rs"]', f'opt-level = "{extra["qzip"]}"']
    return "\n".join(parts) + "\n"


def image_info(path):
    details = inspect(path)
    deps = imports(path)
    require(not hardened_issues(details, "0x8664") and
            all(not needs_private_runtime(n) and n not in BANNED_DLLS for n in deps),
            "CLI hardening or imports changed")
    details.pop("path")
    return dict(sha256=digest(path), bytes=path.stat().st_size, imports=deps, pe=details)


def build(root, name):
    plan = confirm(root)
    require(not any(k.startswith("CARGO_PROFILE_") or k in (
        "CARGO_BUILD_RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTC",
        "CARGO_BUILD_RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER")
        for k, v in os.environ.items() if v), "Unreviewed build overrides")
    require(shutil.disk_usage(root).free >= 12 * 1024**3, "Low disk space")
    dest = root / "builds" / name
    dest.mkdir(parents=True, exist_ok=False)
    target = root / "target"
    command = ["cargo", "--config", "native/release.toml"]
    extra = override(name)
    if extra:
        config = dest / "profile.toml"
        config.write_bytes(extra.encode())
        command += ["--config", str(config)]
    command += ["build", "--target", TARGET, "--target-dir", str(target),
                "--release", "--locked", "--offline", "-j", "3",
                "--message-format=json-render-diagnostics", "--manifest-path",
                "qzip-rs/Cargo.toml", "--bin", "qzip"]
    builder = digest(Path(__file__))
    started = stamp()
    print("Starting", name, started, flush=True)
    with (dest / "artifacts.jsonl").open("xb") as out, (dest / "compiler.log").open("xb") as err:
        subprocess.run(command, cwd=root / "src", stdout=out, stderr=err, check=True)
    exe = target / TARGET / "release/qzip.exe"
    events = [json.loads(line) for line in (dest / "artifacts.jsonl").read_bytes().splitlines()]
    artifact, = [e for e in events if e["reason"] == "compiler-artifact" and
                 e["target"]["name"] == "qzip" and e["target"]["kind"] == ["bin"]]
    profile = artifact["profile"]
    require(events[-1] == {"reason": "build-finished", "success": True}
            and Path(artifact["executable"]) == exe and not artifact["features"]
            and profile["opt_level"] == PROFILES[name].get("qzip", "3")
            and not profile["debug_assertions"] and not profile["test"]
            and Path(artifact["manifest_path"]) == root / "src/qzip-rs/Cargo.toml",
            "Unexpected CLI build artifact")
    require(artifact["package_id"].endswith(("#" + plan["cli_version"], "@" + plan["cli_version"])),
            "Unexpected CLI package version")
    require(confirm(root) == plan and digest(Path(__file__)) == builder,
            "Inputs changed while compiling")
    output = dest / "qzip.exe"
    shutil.copyfile(exe, output)
    image = image_info(output)
    require(binding(output, gui=False)["sha256"] == image["sha256"] == digest(exe),
            "CLI copy failed")
    result = dict(name=name, started=started, finished=stamp(), args=command,
                  source_plan=digest(root/"plan.json"), builder_sha256=builder, profile=profile,
                  package_id=artifact["package_id"], config=extra, image=image,
                  artifacts_sha256=digest(dest/"artifacts.jsonl"), log_sha256=digest(dest/"compiler.log"))
    save(dest / "variant.json", result)
    print("Built", name, result["finished"], image["bytes"], image["sha256"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    commands = parser.add_subparsers(dest="action", required=True)
    prep = commands.add_parser("prepare")
    prep.add_argument("--receipt", type=Path, required=True)
    prep.add_argument("--sha256", required=True)
    compile_one = commands.add_parser("build")
    compile_one.add_argument("variant", choices=tuple(PROFILES))
    commands.add_parser("confirm")
    args = parser.parse_args()
    root = check_root(args.root)
    if args.action == "prepare":
        prepare(root, args.receipt.resolve(strict=True), args.sha256)
    elif args.action == "build":
        build(root, args.variant)
    else:
        plan = confirm(root)
        print("Source, toolchain and portable confirmed", plan["commit"])


if __name__ == "__main__":
    main()
