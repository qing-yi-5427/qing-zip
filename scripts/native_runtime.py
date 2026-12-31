"""Check the exact runtime delivered to a native x64 installation, without loading it."""
from __future__ import annotations

from pathlib import Path
import zipfile

from audit_pe_security import imports, inspect
from native_build import BANNED_DLLS, ROOT, sha
from slim_python_runtime import ADAPTERS, MODULES, STDLIB, UPSTREAM, windows_acefile
from slim_resources import ZPAQ_SOURCE_FILES
from x64_runtime import checked_files, read_manifest, x64_runtime_files

PE_SUFFIXES = {".dll", ".exe", ".pyd", ".sfx"}


def verify_python(target):
    source = ROOT / "runtime/python"
    origin = read_manifest(source / "provenance.json")
    record = read_manifest(target / "provenance.json")
    expected = set(UPSTREAM + ADAPTERS + (STDLIB,))
    if (any(record[k] != origin[k] for k in ("url", "version", "sha256")) or
            record.get("upstream_files") != origin["files"] or set(record["files"]) != expected):
        raise ValueError("Unexpected embedded Python source or module inventory")
    checked_files(target, record["files"])
    for name in UPSTREAM + ADAPTERS:
        data = (source / name).read_bytes()
        if name == "acefile.py":
            data = windows_acefile(data)
        if (target / name).read_bytes() != data:
            raise ValueError(f"Changed embedded worker input {name}")
    with zipfile.ZipFile(target / STDLIB) as packed, zipfile.ZipFile(source / STDLIB) as original:
        expected = {module + ".pyc" for module in MODULES}
        expected.update(name for name in original.namelist() if name.startswith("encodings/"))
        if packed.namelist() != sorted(expected) or any(
                packed.read(n) != original.read(n) for n in expected):
            raise ValueError("Embedded Python bytecode differs from its reviewed source")


def verify_zpaq(target):
    members = ZPAQ_SOURCE_FILES | {Path("zpaq/COPYING"), Path("zpaq/SOURCE.json")}
    with zipfile.ZipFile(target / "sources.zip") as packed:
        if packed.namelist() != sorted(p.name for p in members) or any(
                packed.read(p.name) != (ROOT / "runtime" / p).read_bytes() for p in members):
            raise ValueError("ZPAQ modified sources differ from their reviewed inputs")


def audit_runtime(stage):
    # Verify source provenance and NanaZip bridge headers first. Then compare
    # the bytes of the finished runtime, including both derived ZIP files.
    inputs = x64_runtime_files(ROOT)
    runtime = stage / "runtime"
    expected = {p for p in inputs if p.parts[0] != "python" and p not in ZPAQ_SOURCE_FILES}
    for p in expected:
        if sha(runtime / p) != sha(ROOT / "runtime" / p):
            raise ValueError(f"Runtime changed during packaging: {p}")
    expected.add(Path("zpaq/sources.zip"))
    expected.update(Path("python") / name for name in UPSTREAM + ADAPTERS + (STDLIB, "provenance.json"))
    actual = {p.relative_to(runtime) for p in runtime.rglob("*") if p.is_file()}
    if expected != actual:
        raise ValueError("Unreviewed runtime file or missing reviewed member")
    verify_python(runtime / "python")
    verify_zpaq(runtime / "zpaq")
    images = {}
    for relative in sorted(actual):
        if relative.suffix.lower() not in PE_SUFFIXES:
            continue
        path = runtime / relative
        info, dlls = inspect(path), imports(path)
        # The official Windows x64 release includes the same standalone
        # x86 SFX stub as 0.18.0. It is never mapped into our GUI or worker.
        machine = "0x014c" if relative == Path("7zip/7z.sfx") else "0x8664"
        if info["machine"] != machine or BANNED_DLLS.intersection(dlls):
            raise ValueError(f"Unexpected runtime PE type or import: {relative}")
        images[relative.as_posix()] = dict(machine=machine, imports=dlls,
                                           adjacent=[dll for dll in dlls if (path.parent / dll).is_file()])
    versions = {name: read_manifest(runtime / name / "provenance.json")["version"]
                for name in ("7zip", "nanazip", "python")}
    versions["zpaq"] = read_manifest(runtime / "zpaq/SOURCE.json")["version"]
    return dict(versions=versions, images=images, file_count=len(actual))
