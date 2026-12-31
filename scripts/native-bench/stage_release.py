"""Preserve or verify the exact 0.18.0 x64 Release portable reference."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import zipfile

from inventory import BASE


PACKAGE = "qing-zip-0.18.0-portable.zip"
SUM = PACKAGE + ".sha256"
SHA256 = "e6d55f047ec85f04ecad13f70096c6efdca5aeabc6af104212f83519cbae6d2a"


def file_hash(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify_zip(root):
    if (root / SUM).read_text(encoding="utf-8-sig").split() != [SHA256, PACKAGE]:
        raise ValueError("The checksum receipt differs from the original release")
    if file_hash(root / PACKAGE) != SHA256:
        raise ValueError("Unexpected portable package digest")


def manifest(root, *, extract=False):
    verify_zip(root)
    files = {}
    release = root / "release"
    if extract:
        release.mkdir(exist_ok=False)
    if release.resolve(strict=True) != release:
        raise ValueError("Expected a local release directory")
    with zipfile.ZipFile(root / PACKAGE) as package:
        for entry in package.infolist():
            if entry.is_dir():
                continue
            name = entry.filename
            target = release / name
            if (not target.resolve().is_relative_to(release)
                    or target.resolve() != target or name in files):
                raise ValueError("Unexpected portable package layout")
            with package.open(entry) as stream:
                files[name] = hashlib.file_digest(stream, "sha256").hexdigest()
            if extract:
                target.parent.mkdir(parents=True, exist_ok=True)
                with package.open(entry) as stream, target.open("xb") as output:
                    shutil.copyfileobj(stream, output)
    actual = {p.relative_to(release).as_posix(): file_hash(p)
              for p in release.rglob("*") if p.is_file()}
    if files != actual:
        raise ValueError("Extracted portable files differ from the pinned archive")
    return dict(commit=BASE, name=PACKAGE, sha256=SHA256, files=files)


def stage(source, out):
    verify_zip(source)
    out.mkdir(parents=True, exist_ok=True)
    if any((out / name).exists() for name in (PACKAGE, SUM, "release", "release.json")):
        raise FileExistsError("Release evidence already present, verify it without --source")
    for name in (PACKAGE, SUM):
        with (source / name).open("rb") as stream, (out / name).open("xb") as dest:
            shutil.copyfileobj(stream, dest)
    with (out / "release.json").open("x", encoding="utf-8") as output:
        json.dump(manifest(out, extract=True), output, ensure_ascii=False, indent=2)


def verify_release(root):
    receipt = manifest(root.resolve())
    if json.loads((root / "release.json").read_text(encoding="utf-8-sig")) != receipt:
        raise ValueError("The release receipt does not match the archived package")
    return receipt


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, help="Original dist/0.18.0-x64. Omit to verify.")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if args.source:
        stage(args.source.resolve(strict=True), args.out.resolve())
    verified = verify_release(args.out)
    print(f"verified {len(verified['files'])} files, {PACKAGE} SHA-256 {SHA256}")


if __name__ == "__main__":
    main()
