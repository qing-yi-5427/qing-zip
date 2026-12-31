"""Assemble native application files in a disposable staging directory."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile

import native_gpui as gpui
from native_build import BIN, DOCUMENT_TYPES, IMAGES, ROOT, audit_images, icon_images, package_images, sha
from native_nsis import distributions
from slim_resources import (LZMA_NOTICE, notice_guide, stage_modified_crate,
                            stage_notices_and_zpaq, stage_x64_runtime)
from x64_runtime import x64_runtime_files


PLAIN_DOCS = ("LICENSE", "SECURITY.md", "docs/archive-recovery.md", "docs/deep-extraction.md")
GUIDES = {"README.md": "docs/native/portable.md", "CONTRIBUTING.md": "docs/native/package-guide.md"}


def stage_guides(stage, version):
    for name in PLAIN_DOCS:
        target = stage / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / name, target)
    for name, source in GUIDES.items():
        template = (ROOT / source).read_text(encoding="utf-8")
        if "{{VERSION}}" not in template:
            raise ValueError(f"Missing application version in {source}")
        (stage / name).write_text(template.replace("{{VERSION}}", version), encoding="utf-8",
                                  newline="\n")


def stage_files(stage, icon, inventory, nsis, nsis_version, version):
    stage.mkdir()
    for name in IMAGES:
        shutil.copyfile(BIN / name, stage / name)
    stage_guides(stage, version)
    (stage / "assets/icons").mkdir(parents=True)
    for kind in DOCUMENT_TYPES:
        relative = f"assets/icons/{kind}.ico"
        shutil.copyfile(icon.parent / relative, stage / relative)
    (stage / "assets/qing-zip.png").write_bytes(icon_images(icon)[128])
    stage_x64_runtime(ROOT / "runtime", stage, x64_runtime_files(ROOT))
    stage_notices_and_zpaq(ROOT, stage, notice_inventory=inventory)
    stage_extra_notices(stage, nsis, nsis_version)
    # Confirm that the packaged images, not just their Cargo sources, are hardened.
    return audit_images(stage)


def nsis_notice(version):
    return (f"\nNSIS {version} setup and uninstaller: licenses/NSIS-COPYING.txt\n"
            f"Upstream source and distribution: https://sourceforge.net/projects/nsis/files/NSIS%203/{version[1:]}/\n")


def stage_extra_notices(stage, nsis, nsis_version):
    stage_modified_crate(ROOT, stage)
    shutil.copyfile(nsis.parent / "COPYING", stage / "licenses/NSIS-COPYING.txt")
    with (stage / "licenses/THIRD-PARTY-NOTICES.txt").open("a", encoding="utf-8") as f:
        f.write(gpui.notice() + nsis_notice(nsis_version))


def verify_extra_notices(stage, inventory, nsis_version):
    """Check the loose licenses, modified source notices and complete inventory wrapper."""
    expected = {}
    reviewed = {n for n in reviewed_layout() if n.startswith("licenses/")}
    for line in (ROOT / "scripts/native-licenses.sha256").read_text("utf-8").splitlines():
        digest, name = line.split("  ", 1)
        if (name in expected or name not in reviewed
                or not re.fullmatch("[0-9a-f]{64}", digest) or sha(ROOT / name) != digest):
            raise ValueError(f"Unreviewed third-party notice input: {name}")
        expected[name] = digest
    for filename in ("LICENSE", "README.md", "QING-ZIP-MODIFICATIONS.md", "UPSTREAM.json"):
        key = f"licenses/lzma-rust2-modified-0.23.0/{filename}"
        expected[key] = sha(ROOT / "qzip-rs/vendor/lzma-rust2" / filename)
    expected["licenses/NSIS-COPYING.txt"] = distributions()[nsis_version]["files"]["COPYING"]
    rust = {"licenses/" + n for n in ("native-rust-crates.sha256", "native-rust-files.sha256",
                                       "rav1e-0.7.1/PATENTS", "rust-notices.zip")}
    index = "licenses/THIRD-PARTY-NOTICES.txt"
    if reviewed != expected.keys() | rust | {index}:
        raise ValueError("Missing review for a packaged license")
    for name, digest in expected.items():
        if sha(stage / name) != digest:
            raise ValueError(f"Changed staged third-party notice: {name}")
    suffix = (LZMA_NOTICE + gpui.notice() + nsis_notice(nsis_version)).replace(
        "\n", os.linesep).encode("utf-8")
    if (stage / index).read_bytes() != notice_guide() + inventory + suffix:
        raise ValueError("Changed third-party notice index or source information")
    return expected


def reviewed_layout(contents=None):
    """Make file additions an explicit review, including non-Rust licenses."""
    historical = contents is not None
    if contents is None:
        contents = (ROOT / "scripts/native-payload.txt").read_bytes()
    names = contents.decode("utf-8").splitlines()
    if (names != sorted(set(names)) or len(names) != len({n.casefold() for n in names})
            or any(
                Path(n).is_absolute() or Path(n).as_posix() != n or ".." in Path(n).parts
                or any(c in n for c in '\r\n"$:|*?\\<>') for n in names)):
        raise ValueError("Unexpected native package layout")
    package_images(names, historical=historical)
    return set(names)


def manifest(stage, *, audited_layout=None):
    result = {}
    expected = reviewed_layout(audited_layout)
    images = package_images(expected, historical=audited_layout is not None)
    for p in sorted(stage.rglob("*")):
        if p.resolve(strict=True) != p:
            raise ValueError(f"Redirected package input: {p}")
        if p.is_dir():
            continue
        name = p.relative_to(stage)
        if (name.as_posix() not in expected or
                (len(name.parts) == 1 and (p.suffix.lower() == ".dll" or
                                      p.suffix.lower() == ".exe" and p.name not in images))
                or p.suffix.lower() in {".html", ".js", ".cjs", ".mjs", ".css", ".pdb", ".map"}
                or p.name.lower() in {"webview2loader.dll", "node.exe", "qing_zip_app.dll"}):
            raise ValueError(f"Unexpected package file {name}")
        result[name.as_posix()] = sha(p)
    if missing := expected - set(result):
        raise ValueError(f"Missing native package members: {sorted(missing)}")
    return result


def verify_notices(bundle, inventory):
    """Round-trip every bundled license slice to the reviewed source bytes."""
    for name in ("native-rust-files.sha256", "native-rust-crates.sha256"):
        if (bundle.parent / name).read_bytes() != (ROOT / "licenses" / name).read_bytes():
            raise ValueError(f"Changed staged checksum inventory: {name}")
    declared = {}
    for line in (bundle.parent / "native-rust-files.sha256").read_text("utf-8").splitlines():
        digest, name = line.split("  ", 1)
        if name in declared or not re.fullmatch(r"[a-f0-9]{64}", digest):
            raise ValueError("Duplicate or malformed Rust notice checksum")
        declared[name] = digest
    if (bundle.parent / "THIRD-PARTY-NOTICES.txt").read_bytes().count(inventory) != 1:
        raise ValueError("Missing or duplicated release dependency inventory")
    with zipfile.ZipFile(bundle) as archive:
        if archive.namelist() != ["RUST-LICENSES.txt", "index.json"]:
            raise ValueError("Unexpected Rust license archive members")
        index = json.loads(archive.read("index.json"))
        data = archive.read("RUST-LICENSES.txt")
    restored = set()
    header = b"\xef\xbb\xbfRust licenses and notices\r\n"
    if not data.startswith(header):
        raise ValueError("Unexpected Rust license header")
    offset = len(header)
    for entry in index:
        start, size = entry["offset"], entry["size"]
        paths = entry["paths"]
        if (not paths or sorted(set(paths)) != paths or not all(p in declared for p in paths)
                or type(size) is not int or type(start) is not int or size <= 0):
            raise ValueError("Invalid Rust license record")
        section = ("\r\n" + "=" * 72 + "\r\n" + "\r\n".join(paths) +
                   "\r\n" + "-" * 72 + "\r\n").encode("utf-8")
        if start != offset + len(section) or data[offset:start] != section:
            raise ValueError("Invalid Rust license index or unexpected text between records")
        chunk = data[start:start+size]
        offset = start + size + 2
        if (len(chunk) != size or hashlib.sha256(chunk).hexdigest() != entry["sha256"]
                or data[offset-2:offset] != b"\r\n"):
            raise ValueError("Damaged Rust license archive")
        for name in paths:
            source = ROOT / "licenses" / name
            if not source.resolve(strict=True).is_relative_to(ROOT / "licenses/rust"):
                raise ValueError("Unexpected license source")
            if name in restored or declared[name] != entry["sha256"] or source.read_bytes() != chunk:
                raise ValueError(f"License round-trip failed: {name}")
            restored.add(name)
    required = {item.strip() for line in inventory.decode("utf-8").splitlines()
                if line.strip().startswith("Notices: rust/") for item in line.split("Notices: ", 1)[1].split(",")}
    if offset != len(data) or not required or not required <= restored:
        raise ValueError("Incomplete Rust notices")
    outside = "rav1e-0.7.1/PATENTS"
    if (restored | {outside} != declared.keys() or sha(bundle.parent / outside) != declared[outside]
            or (bundle.parent / outside).read_bytes() != (ROOT / "licenses" / outside).read_bytes()):
        raise ValueError("Packaged Rust notice set differs from the native inventory")
    return len(restored)


def portable_zip(stage, output, files):
    with zipfile.ZipFile(output, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as archive:
        for name in sorted(files):
            entry = zipfile.ZipInfo(name)
            entry.compress_type = zipfile.ZIP_DEFLATED
            with (stage / name).open("rb") as source, archive.open(entry, "w") as target:
                shutil.copyfileobj(source, target)
    with zipfile.ZipFile(output) as archive:
        if archive.namelist() != sorted(files):
            raise ValueError("Duplicate or missing portable file")
        for name, expected in files.items():
            with archive.open(name) as stream:
                if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
                    raise ValueError(f"Portable file differs from stage: {name}")


def engine_sources(directory, cache, offline, version):
    args = [sys.executable, "-X", "utf8", str(ROOT / "scripts/package-engine-sources.py"),
            "--native", "--output-directory", directory]
    if cache:
        args.extend(("--source-cache", cache.resolve(strict=True)))
    if offline:
        args.append("--offline")
    subprocess.run(args, cwd=ROOT, check=True)
    archive = directory / f"qing-zip-{version}-engine-sources.zip"
    # The existing packager also verifies a pre-existing archive against
    # pinned input bytes and the exact list of source members. Reuse it here.
    subprocess.run(args, cwd=ROOT, check=True)
    return archive


def smoke(archive):
    """Exercise only packaged CLI + workers on ordinary disposable files."""
    with tempfile.TemporaryDirectory(prefix="qing-release-smoke-") as work:
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith(
            ("WEBVIEW2_", "OPEN_ARCHIVE_", "OA_", "QZ_", "QING_TEST_", "QING_ZIP_"))}
        for var in ("TEMP", "TMP", "LOCALAPPDATA", "APPDATA"):
            path = Path(work) / var
            path.mkdir()
            env[var] = str(path)
        env["QING_ZIP_ISOLATED"] = "1"
        command = [sys.executable, "-X", "utf8", str(ROOT / "scripts/check-public-package.py"),
                   "--native", "--ordinary-only", archive]
        run = subprocess.run(command, cwd=work, env=env, check=True, timeout=240,
                             stdout=subprocess.PIPE, encoding="utf-8", stdin=subprocess.DEVNULL,
                             creationflags=subprocess.CREATE_NO_WINDOW)
        return run.stdout.splitlines()


def checksum(path):
    value = sha(path)
    with path.with_name(path.name + ".sha256").open("x", encoding="ascii") as receipt:
        receipt.write(f"{value}  {path.name}\n")
    return dict(sha256=value, bytes=path.stat().st_size)
