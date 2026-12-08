"""Stage the x64 embedded interpreter for qing-zip's two isolated workers."""
import hashlib
import json
import shutil
import zipfile
from pathlib import Path

from x64_runtime import checked_files, read_manifest


# Updating CPython requires reviewing the module set, including imports that
# only happen on other Windows locales.
STDLIB = "python314.zip"
REVIEWED_STDLIB = "4e97b321fe7f470c5a2cda0414f2b9caa896835edadf03eef251a0ebc3c24cc3"
REVIEWED_ACEFILE = "bc701569ad8521964c62256472ab44976ac57fb46e52b147a21018bc96348f1f"
UPSTREAM = (
    "python.exe", "python314.dll", "python314._pth", "LICENSE.txt",
    "vcruntime140.dll", "_ctypes.pyd", "libffi-8.dll", "_bz2.pyd",
)
ADAPTERS = ("ace_worker.py", "acefile.py", "disc_worker.py", "LICENSE-ACEFILE.md")

# CPython 3.14 freezes the startup modules (os, codecs, io, zipimport, etc.)
# in python314.dll. Keep all encodings for Windows startup and ACE code pages,
# including alias and dynamic Windows codec lookup. ACE's Blowfish and key
# derivation are in acefile.py. ISZ uses both built-in zlib and _bz2.
MODULES = """
    _weakrefset bz2 collections/__init__ compression/__init__
    compression/_common/__init__ compression/_common/_streams
    contextlib copyreg ctypes/__init__ ctypes/_endian ctypes/_layout
    datetime enum fnmatch functools glob json/__init__ json/decoder
    json/encoder json/scanner keyword operator pathlib/__init__ pathlib/_os
    re/__init__ re/_casefix re/_compiler re/_constants re/_parser
    reprlib struct sysconfig/__init__ threading types
    _py_warnings linecache token tokenize warnings weakref
""".split()


def windows_acefile(data: bytes) -> bytes:
    """Use the interpreter's Windows identifier without probing WMI or the host name."""
    if hashlib.sha256(data).hexdigest() != REVIEWED_ACEFILE:
        raise ValueError("Unreviewed acefile.py source for x64 workers")
    if (data.count(b"import platform\r\n") != 1 or data.count(b"platform.system() == 'Windows'") != 2
            or data.count(b"platform.system() != 'Windows'") != 1):
        raise ValueError("Unexpected platform checks in acefile.py")
    # The two positive tests select Win32 APIs and reserved names. The
    # negative test in acefile's standalone utility gates seekable stdin.
    # Preserve line numbers, licensing and all decoder code byte-for-byte.
    return (data.replace(b"import platform\r\n", b"# qing-zip x64 uses sys.platform for Windows checks.\r\n")
            .replace(b"platform.system() == 'Windows'", b"sys.platform == 'win32'")
            .replace(b"platform.system() != 'Windows'", b"sys.platform != 'win32'"))


def stage_python_runtime(source: Path, target: Path) -> None:
    """Create a fresh worker directory from the reviewed x64 distribution."""
    source = source.resolve(strict=True)
    record = read_manifest(source / "provenance.json")
    version = record["version"]
    upstream = record["files"]
    if (record["url"] != f"https://www.python.org/ftp/python/{version}/python-{version}-embed-amd64.zip"
            or len(record["sha256"]) != 64 or upstream.get(STDLIB) != REVIEWED_STDLIB
            or not set(UPSTREAM) <= upstream.keys()):
        raise ValueError("Unreviewed embedded Python runtime for x64 workers")
    checked_files(source, upstream)
    for name in ADAPTERS:
        path = source / name
        if not path.is_file() or path.resolve() != path:
            raise ValueError(f"Missing or redirected Python worker input: {name}")

    acefile = windows_acefile((source / "acefile.py").read_bytes())
    target.mkdir(parents=True, exist_ok=False)
    for name in UPSTREAM + ADAPTERS:
        if name == "acefile.py":
            (target / name).write_bytes(acefile)
        else:
            shutil.copy2(source / name, target / name)
    with zipfile.ZipFile(source / STDLIB) as original, zipfile.ZipFile(target / STDLIB, "x") as trimmed:
        names = {module + ".pyc" for module in MODULES}
        names.update(name for name in original.namelist() if name.startswith("encodings/"))
        for name in sorted(names):
            # Retain the exact upstream bytecode and timestamps, independent
            # of the packaging host's Python version and local time.
            entry = zipfile.ZipInfo(name, original.getinfo(name).date_time)
            trimmed.writestr(entry, original.read(name), zipfile.ZIP_DEFLATED, compresslevel=9)

    record["upstream_files"] = upstream
    record["acefile_source"] = {"path": "runtime/python/acefile.py", "sha256": REVIEWED_ACEFILE}
    record["modifications"] = [
        "Selected CPython files for ace_worker.py and disc_worker.py using scripts/slim_python_runtime.py.",
        f"Repacked {STDLIB} with a subset of the original, unmodified bytecode.",
        "In the x64 copy of acefile.py, replaced three platform.system() Windows checks with "
        "sys.platform comparisons to 'win32' and removed the platform import.",
    ]
    record["files"] = {
        name: hashlib.sha256((target / name).read_bytes()).hexdigest()
        for name in sorted(UPSTREAM + ADAPTERS + (STDLIB,))
    }
    (target / "provenance.json").write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
