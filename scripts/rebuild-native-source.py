"""Rebuild a trusted native source ZIP, independent of a Git checkout or target cache.

Use only known project sources with separately verified pins. Builds run Cargo build
scripts. Provide the original portable ZIP next to build.json, a prepared offline Cargo
cache and reviewed NSIS. This does not produce
an installer, execute the GUI, or replace any release artifact.
"""
from __future__ import annotations

import argparse
from contextlib import contextmanager
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import zipfile


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def require(condition, why):
    if not condition:
        raise ValueError(why)


def is_reserved(part):
    if hasattr(os.path, "isreserved"):
        return os.path.isreserved(part)
    return Path(part).is_reserved()


def unpack(source, folder, build):
    prefix = "qing-zip-" + build["version"] + "/"
    names = set()
    with zipfile.ZipFile(source) as archive:
        require(archive.comment == build["start_commit"].encode("ascii"), "Different source commit")
        for entry in archive.infolist():
            name = entry.filename
            require(name.startswith(prefix) and not any(c in name for c in "\\:"), name)
            if name == prefix:
                continue
            parts = name[len(prefix):].removesuffix("/").split("/")
            require(all(x and x.casefold() not in (".", "..", ".git")
                        and x == x.rstrip(". ") and not is_reserved(x) for x in parts), name)
            dest = folder.joinpath(*parts)
            require(dest not in names and dest.resolve() == dest and dest.is_relative_to(folder), name)
            names.add(dest)
            if entry.is_dir():
                dest.mkdir(parents=True, exist_ok=True)
            else:
                dest.parent.mkdir(parents=True, exist_ok=True)
                with dest.open("xb") as out:
                    out.write(archive.read(entry))
    actual = {p for p in names if p.is_file()}
    for name, expected in build["inputs"].items():
        file = folder / name
        require(file in actual and digest(file) == expected, f"Input differs: {name}")
    require(not (folder / "native/target").exists(), "Must start with an empty target")
    return len(actual)


@contextmanager
def scratch_environment(root):
    temp = root / "tmp"
    temp.mkdir()
    remove = ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX")
    update = dict(GIT_CEILING_DIRECTORIES=str(root.parent), CARGO_NET_OFFLINE="true",
                  TEMP=str(temp), TMP=str(temp), TMPDIR=str(temp), PYTHONDONTWRITEBYTECODE="1")
    previous = tempfile.tempdir
    saved = {key: os.getenv(key) for key in (*remove, *update)}
    try:
        for var in remove:
            os.environ.pop(var, None)
        tempfile.tempdir = str(temp)
        os.environ.update(update)
        yield
    finally:
        tempfile.tempdir = previous
        for var, value in saved.items():
            if value is None:
                os.environ.pop(var, None)
            else:
                os.environ[var] = value


def image_facts(data):
    """Compare link metadata as well as hashes. Never rewrite or execute these bytes."""
    offset = struct.unpack_from("<I", data, 60)[0]
    require(data[offset:offset+4] == b"PE\0\0", "Not a Windows image")
    count, stamp = struct.unpack_from("<HI", data, offset + 6)
    optional, = struct.unpack_from("<H", data, offset + 20)
    table = offset + 24 + optional
    require(count and table + count * 40 <= len(data), "Missing section table")
    # Preserve order and repeated names. The complete file hash is authoritative,
    # including headers, alignment gaps and bytes outside the section table.
    sections = []
    for row in range(table, table + 40 * count, 40):
        name, size, address, length, start = struct.unpack_from("<8sIIII", data, row)
        require(start + length <= len(data), "Incomplete image section")
        raw = memoryview(data)[start:start + length]
        sections.append(dict(name=name.rstrip(b"\0").decode("ascii"), rva=address,
                             virtual_size=size, raw_size=length, sha256=hashlib.sha256(raw).hexdigest()))
    return dict(sha256=hashlib.sha256(data).hexdigest(), size=len(data), coff_timestamp=stamp,
                sections=sections)


def compare_images(original, rebuilt):
    """Report the scope of drift without including executable contents in logs."""
    facts = dict(original=image_facts(original), rebuilt=image_facts(rebuilt))
    if original == rebuilt:
        return facts
    # Compare equal offsets only. Alignment changes can shift everything
    # following a single changed byte. Do not use this for acceptance.
    common = min(len(original), len(rebuilt))
    changed, affected = 0, 0
    for i in range(0, common, 4096):
        end = min(common, i + 4096)
        a, b = original[i:end], rebuilt[i:end]
        if a != b:
            affected += 1
            changed += sum(x != y for x, y in zip(a, b))
    facts["difference"] = dict(common_size=common, differing_bytes=changed,
                               affected_4k_blocks=affected, unmatched_tail=abs(len(original)-len(rebuilt)))
    return facts


def examine(folder, build, nsis, reference):
    sys.path.insert(0, str(folder / "scripts"))
    from native_build import (BIN, ROOT, audit_images, dependency_graph, document_icons,
                              matching_icon, native_version, sha)
    from native_installer import compiler
    from native_notices import verify
    from native_package import (manifest, portable_zip, smoke, stage_files, verify_extra_notices,
                                verify_notices)
    from native_provenance import compile_or_reuse, verify_unchanged
    from native_runtime import audit_runtime
    require(ROOT == folder and native_version() == build["version"], "Wrong source")
    fresh = compile_or_reuse([], reuse=True)
    for field in ("schema", "sources", "gpui", "rustflags", "target", "manifests"):
        require(fresh[field] == build["provenance"][field], f"Different {field}")
    graph = dependency_graph("cargo", offline=True, patched=True)
    require([f"{n} {v}" for n, v in sorted(graph)] == build["packages"], "Rust packages")
    inventory = verify(graph)
    compiler_path, version = compiler(nsis)
    require(version == build["nsis"]["version"]
            and sha(compiler_path) == build["nsis"]["compiler_sha256"], "Different NSIS")
    icon = matching_icon(BIN)
    require(sha(icon) == build["icon_sha256"], "Program icon")
    stage = folder / ("qing-zip-" + native_version() + "-portable")
    archive = stage.with_name(stage.name + ".zip")
    compiled = audit_images(BIN)
    require(stage_files(stage, icon, inventory, compiler_path, version, native_version()) == compiled,
            "Staged binaries")
    modes = {name: sorted(k for k in set(img) | set(build["images"][name])
                          if k != "sha256" and img.get(k) != build["images"][name].get(k))
             for name, img in compiled.items()}
    require(not any(modes.values()), f"Image attributes differ: {modes}")
    for field, value in (
        ("runtime", audit_runtime(stage)),
        ("document_icons", document_icons(stage, stage / "qing-zip.exe")),
        ("notice_files", verify_notices(stage / "licenses/rust-notices.zip", inventory)),
        ("extra_notices", verify_extra_notices(stage, inventory, version)),
    ):
        require(json.loads(json.dumps(value)) == build[field], f"Different {field}")
    files = manifest(stage)
    require(set(files) == set(build["files"]), "File set changed")
    changed = sorted(k for k in files if files[k] != build["files"][k])
    require(set(changed) <= set(compiled), f"Non-executable file changed: {changed}")
    portable_zip(stage, archive, files)
    lines = smoke(archive)
    require(lines and lines == build["ordinary_cli_tests"], "Different CLI smoke results")
    verify_unchanged(fresh)
    expected = build["artifacts"][archive.name]["sha256"]
    require(digest(reference) == expected, "Reference portable ZIP changed")
    with zipfile.ZipFile(reference) as original, zipfile.ZipFile(archive) as rebuilt:
        comparison = {k: compare_images(original.read(k), rebuilt.read(k)) for k in compiled}
    for key, facts in comparison.items():
        require(facts["original"]["sha256"] == build["files"][key]
                and facts["rebuilt"]["sha256"] == files[key], f"Wrong image: {key}")
    actual = digest(archive)
    return dict(receipt=fresh, files=files, changed=changed, compiled=compiled, smoke=lines,
                images_identical=not changed, comparison=comparison, portable_identical=actual == expected,
                portable_sha256=actual, expected_portable_sha256=expected, packages=len(graph), nsis=version)


def check_identity(info):
    require(info["images_identical"] and not info["changed"],
            f"Different executable images: {info['changed']}")
    require(info["portable_identical"] and info["portable_sha256"] == info["expected_portable_sha256"],
            "Different portable ZIP")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--source-sha256", required=True)
    parser.add_argument("--build", type=Path, required=True)
    parser.add_argument("--pin", required=True)
    parser.add_argument("--nsis", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--require-identical", action="store_true",
                        help="Fail on any executable or portable ZIP difference, preserving the report")
    args = parser.parse_args()
    require(os.name == "nt" and not sys.flags.optimize, "Use standard Windows Python")
    require(digest(args.build) == args.pin and digest(args.source) == args.source_sha256, "Pins")
    build = json.loads(args.build.read_bytes())
    require(build["start_commit"] == build["end_commit"] and not build["dirty"]
            and not build["reused_existing_binaries"], "Require a clean release")
    bundle = f"qing-zip-{build['version']}-portable.zip"
    reference = args.build.with_name(bundle)
    require(digest(reference) == build["artifacts"][bundle]["sha256"], "Wrong portable ZIP")
    parent = args.out.resolve().parent
    require(parent.is_dir() and not args.out.exists(), "Use a new output directory")
    args.out.mkdir()
    info = dict(complete=False, require_identical=args.require_identical, started=datetime.now(timezone.utc).isoformat(),
                archive=args.source_sha256, manifest=args.pin, commit=build["start_commit"],
                script=digest(Path(__file__)))
    try:
        with tempfile.TemporaryDirectory(prefix="qr-", dir=parent) as name:
            root = Path(name)
            require(root.resolve(strict=True) == root and root.parent == parent, "Scratch location")
            info["source_files"] = unpack(args.source, root, build)
            with scratch_environment(root):
                boundary = subprocess.run(["git", "rev-parse", "--is-inside-work-tree"], cwd=root,
                                          capture_output=True, stdin=subprocess.DEVNULL)
                require(boundary.returncode != 0, "Parent checkout visible")
                with (args.out / "build.log").open("xb") as log:
                    subprocess.run([sys.executable, "-B", "-X", "utf8", "scripts/build-native.py",
                                    "--build-only", "--offline"], cwd=root, check=True,
                                   stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
                info.update(examine(root, build, args.nsis.resolve(strict=True), reference))
            require(digest(args.source) == args.source_sha256 and digest(args.build) == args.pin,
                    "Inputs changed")
            require(root.resolve(strict=True) == root and root.parent == parent, "Scratch changed")
        require(not root.exists(), "Incomplete cleanup")
        info["complete"] = True
    finally:
        log = args.out / "build.log"
        if log.is_file():
            info["log_sha256"] = digest(log)
        info["finished"] = datetime.now(timezone.utc).isoformat()
        with (args.out / "receipt.json").open("x", encoding="utf-8") as out:
            json.dump(info, out, indent=2, ensure_ascii=False)
    print(info["source_files"], "files. Different executable hashes:", info["changed"])
    print("Portable ZIP identical:", info["portable_identical"])
    if args.require_identical:
        check_identity(info)


if __name__ == "__main__":
    main()
