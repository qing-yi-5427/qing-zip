"""Verify ordinary, self-created files independently of qing-zip's result panel."""
from __future__ import annotations

from datetime import datetime
import hashlib
import json
from pathlib import Path
import subprocess
import zipfile

from host import digest, environment, require


ROOT = Path(__file__).resolve().parents[2]
ZIP_METHODS = {"Store": 0, "Deflate": 8, "Deflate64": 9, "BZip2": 12, "LZMA": 14,
               "ZSTD": 93, "XZ": 95, "PPMd": 98}


def hashed(data):
    return hashlib.sha256(data).hexdigest()


def checked_reader(exe, nana):
    # Do not fall through to PATH, an installed engine or another test directory.
    directory, name = (("nanazip", "NanaZip.Universal.Console.exe") if nana else ("7zip", "7z.exe"))
    manifest = ROOT / "runtime" / directory / "provenance.json"
    expected = {k: v for k, v in json.loads(manifest.read_bytes())["files"].items()
                if k.lower().endswith((".exe", ".dll"))}
    tool = exe.parent / "runtime" / directory / name
    require(tool.resolve(strict=True) == tool and name in expected, "Unexpected decoder location")
    binaries = {}
    for path in tool.parent.iterdir():
        require(path.resolve(strict=True) == path and path.is_file(), "Unexpected reader path")
        if path.suffix.lower() in {".exe", ".dll"}:
            binaries[path.name] = digest(path)
    require(binaries == expected, f"{directory} decoder set differs from checked-in provenance")
    return tool


def reader(exe, root, file, command, *, nana=False):
    require(file.resolve(strict=True).is_relative_to(root) and file.is_file(),
            "Unexpected archive location")
    tool = checked_reader(exe, nana)
    process = subprocess.run([tool, *command, "--", file], cwd=root, stdin=subprocess.DEVNULL,
                             env=environment(root/"reader-profile", False, {}),
                             creationflags=subprocess.CREATE_NO_WINDOW, capture_output=True, timeout=30)
    require(process.returncode == 0, f"{tool.name} failed ({process.returncode}) while reading {file.name}")
    return process.stdout


def contents(exe, root, file, *, nana=False):
    return reader(exe, root, file, ["x", "-so", "-y", "-bsp0", "-bse2"], nana=nana)


def fields(block):
    return dict(line.split(" = ", 1) for line in block.splitlines() if " = " in line)


def split_metadata(text):
    header, divider, body = text.replace("\r\n", "\n").partition("\n----------\n")
    require(divider, "No 7-Zip member list")
    entries = [fields(block) for block in body.strip().split("\n\n") if block.strip()]
    require(entries and all("Path" in item for item in entries), "Missing archive paths")
    return fields(header), entries


def seven_metadata(exe, root, file):
    text = reader(exe, root, file, ["l", "-slt", "-sccUTF-8", "-bsp0"]).decode("utf-8-sig")
    return split_metadata(text)


def exact_output(root, suffix):
    outputs = [p for p in root.iterdir() if p.is_file() and p.suffix.lower() == suffix]
    require(len(outputs) == 1, f"Unexpected {suffix} output count: {len(outputs)}")
    return outputs[0]


def zip_evidence(exe, root, path, method, source, expected):
    before = digest(path)
    with zipfile.ZipFile(path) as archive:
        require(archive.namelist() == [source.name], "Unexpected ZIP contents")
        item = archive.getinfo(source.name)
        require(item.compress_type == ZIP_METHODS[method],
                f"{method} requested, observed ZIP method {item.compress_type}")
        if method in ("Store", "Deflate", "BZip2", "LZMA"):
            data = archive.read(item)
            decoder = "zipfile"
        else:
            data = contents(exe, root, path, nana=method == "ZSTD")
            decoder = "NanaZip" if method == "ZSTD" else "7-Zip"
    require(data == expected == source.read_bytes() and digest(path) == before,
            "ZIP source, output or decoded bytes differ")
    return dict(archive_sha256=before, source_sha256=hashed(expected), method=item.compress_type,
                compressed_bytes=item.compress_size, bytes=len(data), decoder=decoder)


def verify_timestamp(value, expected_ns):
    expected = datetime.fromtimestamp(expected_ns // 1_000_000_000).strftime("%Y-%m-%d %H:%M:%S")
    require(value[:19] == expected, f"Timestamp mismatch: expected {expected}, got {value}")
