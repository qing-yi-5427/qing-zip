"""Create or check a complete source ZIP for a pinned Windows x64 release.

Read the committed Git tree, never the current working files. No binaries from
the package, Git filters on checkout, installation or publication are needed.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import shutil
import stat
import subprocess
import tempfile
import zipfile

from native_build import ROOT, TARGET, sha
from native_package import checksum


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def release(build, pin):
    raw = build.read_bytes()
    require(hashlib.sha256(raw).hexdigest() == pin, "Build manifest SHA-256 mismatch")
    record = json.loads(raw)
    commit, version = record["start_commit"], record["version"]
    require(re.fullmatch("[0-9a-f]{40}", commit) and commit == record["end_commit"]
            and record["dirty"] is False and record["target"] == TARGET
            and re.fullmatch(r"\d+\.\d+\.\d+(-[A-Za-z0-9.-]+)?", version)
            and record["inputs"], "Expected a clean, pinned native build")
    return record


def git_command(*args):
    return ["git", "--no-replace-objects", "--no-optional-locks", *args]


def inventory(commit):
    require(re.fullmatch("[0-9a-f]{40}", commit), "Invalid Git revision")
    raw = subprocess.check_output(git_command("ls-tree", "-rzl", commit), cwd=ROOT)
    files = {}
    for line in raw.rstrip(b"\0").split(b"\0"):
        attrs, name = line.split(b"\t", 1)
        mode, kind, oid, size = attrs.split()
        path = name.decode("utf-8")
        require(kind == b"blob" and mode in (b"100644", b"100755")
                and re.fullmatch(b"[0-9a-f]{40}", oid) and size.isdigit()
                and path not in files and not any(c in path for c in ":\\")
                and all(part.casefold() not in ("", ".", "..", ".git")
                        for part in path.split("/")), "Unexpected Git entry " + path)
        files[path] = (int(size), oid.decode("ascii"))
    return files


def verify_archive(path, record):
    commit, inputs = record["start_commit"], record["inputs"]
    tree = inventory(commit)
    prefix = "qing-zip-" + record["version"] + "/"
    folders = {prefix}
    for name in tree:
        folders.update(prefix + d.as_posix() + "/" for d in PurePosixPath(name).parents
                       if d != PurePosixPath("."))
    require(inputs.keys() <= tree.keys(), "Untracked build input")
    members, names = set(), set()
    with zipfile.ZipFile(path) as archive:
        require(archive.comment == commit.encode("ascii"), "Source ZIP commit mismatch")
        for entry in archive.infolist():
            full = entry.filename
            key = full.removesuffix("/").casefold()
            require(full.startswith(prefix) and full == entry.orig_filename and key not in names,
                    "Duplicate or unexpected ZIP entry " + full)
            names.add(key)
            kind = stat.S_IFMT(entry.external_attr >> 16)
            if entry.is_dir():
                require(kind in (0, stat.S_IFDIR) and full in folders and entry.file_size == 0,
                        "Unexpected ZIP directory " + full)
                continue
            name = full[len(prefix):]
            require(kind in (0, stat.S_IFREG) and name in tree
                    and entry.file_size == tree[name][0], "Unexpected ZIP file " + name)
            # ZipFile.read checks the CRC. Verify the exact object ID as well
            # as the independent SHA-256 for every recorded build input.
            data = archive.read(entry)
            blob = hashlib.sha1(b"blob %d\0" % len(data), usedforsecurity=False)
            blob.update(data)
            require(blob.hexdigest() == tree[name][1], "Different Git object " + name)
            if name in inputs:
                require(hashlib.sha256(data).hexdigest() == inputs[name],
                        "Wrong build input " + name)
            members.add(name)
    require(members == tree.keys(), "Source ZIP is missing tracked files")
    return dict(files=len(tree), bytes=sum(size for size, _ in tree.values()), inputs=len(inputs))


def package(build, pin, directory, *, expected=None):
    record = release(build, pin)
    name = "qing-zip-" + record["version"]
    path = directory / (name + "-source.zip")
    sidecar = path.with_suffix(".zip.sha256")
    if expected is None:
        require(not path.exists() and not sidecar.exists(), "Choose a fresh output location")
        with tempfile.TemporaryDirectory(dir=directory, prefix=".qing-src-") as scratch:
            draft = Path(scratch) / path.name
            with draft.open("xb") as out:
                subprocess.run(git_command("archive", "--format=zip", "--prefix=" + name + "/",
                                           record["start_commit"]), cwd=ROOT, stdout=out, check=True)
            verify_archive(draft, record)
            expected = sha(draft)
            with draft.open("rb") as source, path.open("xb") as out:
                shutil.copyfileobj(source, out)
        require(sha(path) == expected, "Source ZIP changed during copy")
        checksum(path)
    require(sha(path) == expected and sidecar.read_text("ascii").splitlines()
            == [expected + "  " + path.name], "Source ZIP or sidecar mismatch")
    report = verify_archive(path, record)
    require(sha(build) == pin and sha(path) == expected, "Release inputs changed")
    return dict(commit=record["start_commit"], sha256=expected, archive=path.name, **report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build", required=True, type=Path)
    parser.add_argument("--pin", required=True, help="Trusted build.json SHA-256")
    parser.add_argument("--directory", type=Path, help="Default: directory containing build.json")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--create", action="store_true", help="Write a new ZIP and checksum only")
    mode.add_argument("--verify", metavar="SHA256", help="Read only and check the trusted ZIP SHA-256")
    args = parser.parse_args()
    report = package(args.build, args.pin, args.directory or args.build.parent, expected=args.verify)
    print(json.dumps(report, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
