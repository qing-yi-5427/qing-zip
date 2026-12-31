"""Create a fresh Windows x64 native portable, offline installer and source bundle.

Run from the project root after scripts/native-env.ps1. No install, registry,
publishing or existing distribution replacement is performed.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import subprocess
import tempfile

import native_gpui as gpui
from native_provenance import compile_or_reuse, verify_unchanged
from native_build import (BIN, ROOT, TARGET, audit_images, build_commands, check_hardening,
                          dependency_graph, document_icons, matching_icon, native_version, sha)
from native_installer import compile_installer, compiler, inspect_installer
from native_notices import verify as verify_notices_inventory
from native_nsis import distributions
from native_package import (GUIDES, PLAIN_DOCS, checksum, engine_sources, manifest, portable_zip, smoke,
                            stage_files, verify_extra_notices, verify_notices)
from native_runtime import audit_runtime
from x64_runtime import x64_runtime_files


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, encoding="utf-8").strip()


def fresh_destination(path):
    if path.exists() or path.is_symlink():
        raise FileExistsError(f"Choose a new, unused output directory: {path}")
    path = path.resolve()
    for name in ("native", "native-model", "licenses", "runtime", "qzip-rs", "qzip-gui", "scripts"):
        if path.is_relative_to(ROOT / name):
            raise ValueError("Output must be outside source, build and resource directories")
    return path


def publish(work, destination):
    """Commit a complete local directory only after all checks succeed."""
    parent = destination.parent.resolve(strict=True)
    work = work.resolve(strict=True)
    if (work.parent.parent != parent or not work.parent.name.startswith(".qing-release-")
            or work.name != "payload" or destination.resolve() != destination):
        raise ValueError("Staging and destination directories do not share the expected parent")
    fresh_destination(destination)
    # On Windows rename refuses an existing destination, including an empty
    # directory created between the above check and the filesystem call.
    work.rename(destination)


def package(args, destination, version, dependencies, inventory, nsis, nsis_version, record):
    base = f"qing-zip-{version}"
    icon = matching_icon(BIN)
    audit = audit_images(BIN)
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent, prefix=".qing-release-") as scratch:
        work = Path(scratch).resolve() / "payload"
        work.mkdir()
        stage = work / (base + "-portable")
        archive = work / (base + "-portable.zip")
        setup = work / (base + "-setup.exe")
        packaged = stage_files(stage, icon, inventory, nsis, nsis_version, version)
        if packaged != audit:
            raise ValueError("Packaged PE files differ from the audited Cargo artifacts")
        files = manifest(stage)
        record.update(images=audit, files=files, runtime=audit_runtime(stage), icon_sha256=sha(icon),
                      document_icons=document_icons(stage, stage / "qing-zip.exe"),
                      nsis=dict(version=nsis_version, compiler_sha256=sha(nsis),
                                distribution=distributions()[nsis_version]),
                      packages=[f"{name} {v}" for name, v in sorted(dependencies)],
                      extra_notices=verify_extra_notices(stage, inventory, nsis_version),
                      notice_files=verify_notices(stage / "licenses/rust-notices.zip", inventory))
        portable_zip(stage, archive, files)
        record["ordinary_cli_tests"] = smoke(archive)
        sources = engine_sources(work, args.source_cache, args.offline, version)
        guard = compile_installer(nsis, stage, files, icon, version, setup,
                                  packages=dependencies, cargo=args.cargo, offline=args.offline)
        if guard["nsis_version"] != nsis_version:
            raise ValueError("NSIS version changed during packaging")
        record["nsis"]["deployment_helper"] = guard
        record["nsis_extras"] = inspect_installer(setup, files, guard, icon=icon, audit=record["nsis"])
        if (sha(icon) != record["icon_sha256"] or
                files["assets/qing-zip.png"] != record["nsis"]["icon_png_sha256"]["128"]):
            raise ValueError("Application artwork changed during packaging")
        if manifest(stage) != files or audit_images(BIN) != audit:
            raise ValueError("Staging inputs changed during verification")
        verify_unchanged(record["provenance"])
        for name, digest in record["inputs"].items():
            if sha(ROOT / name) != digest:
                raise ValueError(f"Package input changed during verification: {name}")
        record["artifacts"] = {p.name: checksum(p) for p in (archive, setup, sources)}
        record["end_commit"] = git("rev-parse", "HEAD")
        record["completed_utc"] = datetime.now(timezone.utc).isoformat()
        with (work / "build.json").open("x", encoding="utf-8") as out:
            json.dump(record, out, ensure_ascii=False, indent=2)
        publish(work, destination)
    print("Verified local artifacts:", destination)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--package-only", action="store_true",
                      help="Reuse only Release binaries with a matching Cargo build receipt")
    mode.add_argument("--build-only", action="store_true",
                      help="Compile and record verified native binaries without creating a package")
    mode.add_argument("--plan", action="store_true", help="Print the build plan without building")
    parser.add_argument("--cargo", default="cargo")
    parser.add_argument("--nsis", default="makensis.exe", help="Reviewed NSIS compiler or directory")
    parser.add_argument("--source-cache", type=Path, help="Directory with reviewed upstream source archives")
    parser.add_argument("--offline", action="store_true", help="Use local Cargo and engine source caches")
    parser.add_argument("--output-directory", type=Path, help="Fresh directory for this complete build")
    args = parser.parse_args()
    version = native_version()
    commands = build_commands(args.cargo)
    if args.offline:
        for command in commands:
            command.append("--offline")
    target = args.output_directory or ROOT / "dist" / f"{version}-native-x64"
    if args.plan:
        print(json.dumps(dict(version=version, target=TARGET, commands=commands,
                              prepare="scripts/native_gpui.py",
                              patches=[gpui.patch_metadata(p) for p in gpui.PATCHES],
                              directory=str(target.resolve())), ensure_ascii=False, indent=2))
        return
    if args.build_only:
        dependency_graph(args.cargo, offline=args.offline, patched=True)
        receipt = compile_or_reuse(commands, reuse=False)
        print("Verified native build receipt:", receipt["receipt_sha256"])
        return
    destination = fresh_destination(target)
    nsis, nsis_version = compiler(args.nsis)
    record = dict(version=version, target=TARGET, start_commit=git("rev-parse", "HEAD"),
                  dirty=bool(git("status", "--porcelain", "--untracked-files=normal")),
                  started_utc=datetime.now(timezone.utc).isoformat(),
                  reused_existing_binaries=args.package_only, rustflags=check_hardening(),
                  cargo_commands=[] if args.package_only else commands,
                  runtime_inputs=len(x64_runtime_files(ROOT)),
                  inputs={relative: sha(ROOT / relative) for relative in
                          ("native/release.toml", "native/Cargo.toml", "Cargo.toml", "Cargo.lock",
                           *(p.path.relative_to(ROOT).as_posix() for p in gpui.PATCHES),
                           "scripts/native_gpui.py",
                           "scripts/native_provenance.py",
                           "qzip-rs/Cargo.toml", "qzip-rs/Cargo.lock", "scripts/installer.nsi",
                           "scripts/build-native.py", "scripts/native_installer.py", "scripts/native_icons.py",
                           "scripts/native_nsis.py", "scripts/native-nsis.json",
                           "scripts/native_package.py", "scripts/native-licenses.sha256",
                           *PLAIN_DOCS, *GUIDES.values(),
                           "scripts/native_notices.py", "scripts/native_build.py", "scripts/slim_resources.py",
                           "scripts/native-payload.txt", "scripts/native_runtime.py",
                           "scripts/native-deploy/Cargo.toml", "scripts/native-deploy/Cargo.lock",
                           "scripts/native-deploy/legacy-0.18.0.sha256",
                           *(p.relative_to(ROOT).as_posix() for p in sorted(
                               (ROOT / "scripts/native-deploy/src").glob("*.rs"))))},
                  scope="PE metadata, portable and unpacked setup byte identity, CLI smoke, licenses and "
                        "engine sources. No installation, UI, Windows shell, signing or publication test.")
    dependencies = dependency_graph(args.cargo, offline=args.offline, patched=True)
    inventory = verify_notices_inventory(dependencies)
    record["provenance"] = compile_or_reuse(commands, reuse=args.package_only)
    package(args, destination, version, dependencies, inventory, nsis, nsis_version, record)


if __name__ == "__main__":
    main()
