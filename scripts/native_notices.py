"""Verify or update native Windows Rust notices using only locked local .crate files.

Existing legacy package records remain in the master inventory. Additional
repository/declaration records have pinned hashes in native-notice-sources.json.
Run without --write to audit without changing files.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import tarfile
import tomllib

from native_build import ROOT, dependency_graph, notice_inventory, sha


LICENSES = ROOT / "licenses"
MASTER = LICENSES / "THIRD-PARTY-NOTICES.txt"
EXTERNAL = Path(__file__).with_name("native-notice-sources.json")
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
MATCH = re.compile(r"(?i)(licen[cs]e|copying|notice|unlicense|copyright|patents|authors|third[-_]party[-_]notices)(?:[._-].*)?")
HEADER = "Rust dependencies: union of legacy Windows x64/ARM64 and native x64 graphs, including CLI and build dependencies."
SEPARATOR = "Packages\n--------\n"


def locked_hashes(packages):
    locked = {}
    for path in ("native/Cargo.lock", "qzip-rs/Cargo.lock"):
        entries = tomllib.loads((ROOT / path).read_text(encoding="utf-8"))["package"]
        for entry in entries:
            key = entry["name"], entry["version"]
            if key not in packages or not entry.get("source"):
                continue
            if entry["source"] != REGISTRY or locked.setdefault(key, entry["checksum"]) != entry["checksum"]:
                raise ValueError(f"Ambiguous registry source for {key}")
    # lzma-rust2 0.23.0 is used from both crates.io and a local modified
    # checkout. Its extra license and provenance are staged separately.
    if packages - locked.keys() != {("unarc-rs", "0.8.0")}:
        raise ValueError("Review changed vendored dependencies")
    return locked


def crate_path(cache, key, checksum):
    basename = "-".join(key) + ".crate"
    for path in sorted(cache.glob("index.crates.io-*/" + basename)):
        if path.resolve(strict=True) == path and sha(path) == checksum:
            return path
    raise ValueError(f"No exact Cargo cache match for {basename}. Fetch locked build dependencies first.")


def parse_inventory(text):
    header, sep, body = text.partition(SEPARATOR)
    if not sep:
        raise ValueError("Missing Rust package section")
    matches = list(re.finditer(r"^(\S+) (\S+) \|", body, re.MULTILINE))
    records = {}
    for i, m in enumerate(matches):
        entry = body[m.start():matches[i+1].start() if i+1 < len(matches) else len(body)]
        if m.groups() in records:
            raise ValueError(f"Duplicate inventory entry {m.groups()}")
        records[m.groups()] = entry
    return header, records


def supplemental(record, revision, folder):
    if record["crate_revision"] != revision:
        raise ValueError(f"Unexpected Cargo VCS revision {folder}")
    for name, meta in record["files"].items():
        path = LICENSES / "rust" / folder / name
        if path.resolve(strict=True) != path or sha(path) != meta["sha256"]:
            raise ValueError(f"Missing or modified supplemental text {path}")
        if expected := meta.get("git_blob"):
            data = path.read_bytes()
            actual = hashlib.sha1(f"blob {len(data)}\0".encode() + data).hexdigest()
            if actual != expected:
                raise ValueError(f"Git blob identity mismatch {path}")


def crate_notices(key, path, checksum, external):
    name, version = key
    folder = f"{name}-{version}"
    record = external.get(folder)
    with tarfile.open(path, "r:gz") as archive:
        def read(relative):
            member = archive.getmember(f"{folder}/{relative}")
            if not member.isfile() or member.size > 4 * 1024**2:
                raise ValueError(f"Unexpected notice input {member.name}")
            return archive.extractfile(member).read()

        filenames = {m.name[len(folder)+1:] for m in archive.getmembers()
                     if m.isfile() and m.name.startswith(folder + "/")}
        package = tomllib.loads(read("Cargo.toml").decode("utf-8"))["package"]
        if (package["name"], package["version"]) != key:
            raise ValueError(f"Cargo package metadata mismatch {key}")
        inputs = set()
        for item in filenames:
            p = Path(item)
            if not MATCH.fullmatch(p.name) or p.parts[0] in ("tests", "scripts"):
                continue
            if p.is_absolute() or ".." in p.parts or ":" in item or "\\" in item:
                raise ValueError(f"Unexpected notice member {item}")
            inputs.add(item)
        if record:
            metadata = json.loads(read(".cargo_vcs_info.json")) if ".cargo_vcs_info.json" in filenames else {}
            supplemental(record, metadata.get("git", {}).get("sha1"), folder)
            inputs.add("Cargo.toml.orig" if "Cargo.toml.orig" in filenames else "Cargo.toml")
            if name == "mac":
                inputs.add("README.md")
        if not inputs:
            raise ValueError(f"Missing upstream license for {folder}")
        data = {f"rust/{folder}/{item}": read(item) for item in sorted(inputs)}

    paths = set(data)
    lines = [f"{name} {version} | {package['license']}",
             f"  https://static.crates.io/crates/{name}/{folder}.crate",
             f"  Crate SHA-256: {checksum}"]
    if repo := package.get("repository") or package.get("homepage"):
        lines.append("  Repository: " + repo)
    if record:
        for file, entry in record["files"].items():
            paths.add(f"rust/{folder}/{file}")
            lines.append(f"  Supplemental source ({file}): {entry['url']}")
    if folder == "rav1e-0.7.1":
        # The shipped PATENTS uses CP-1252 quotation marks. Preserve the
        # untouched original next to, not inside, the UTF-8 text bundle.
        original = f"rust/{folder}/PATENTS"
        raw = data.pop(original)
        paths.remove(original)
        text = raw.decode("cp1252")
        if text.encode("cp1252") != raw:
            raise ValueError("PATENTS does not round-trip")
        data[f"{folder}/PATENTS"] = raw
        data[original + ".utf8.txt"] = text.encode("utf-8")
        paths.add(original + ".utf8.txt")
        lines.append(f"  Original bytes: {folder}/PATENTS (separate UTF-8 reading copy in Rust notices)")
    lines.append("  Notices: " + ", ".join(sorted(paths)))
    lines.append("  Status: " + (record["status"] if record else "Preserved from the locked crate."))
    return data, "\n".join(lines) + "\n"


def verify(packages, *, write=False):
    cache = (Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/cache").resolve()
    locked = locked_hashes(packages)
    header, records = parse_inventory(MASTER.read_text(encoding="utf-8"))
    external = json.loads(EXTERNAL.read_text(encoding="utf-8"))
    added = {}
    crate_sums = []
    for key, expected in sorted(locked.items()):
        archive = crate_path(cache, key, expected)
        crate_sums.append(f"{expected}  {archive.name}\n")
        if "  Status: preserved\n" in records.get(key, ""):
            continue  # Existing, reviewed upstream material stays byte-for-byte.
        contents, record = crate_notices(key, archive, expected, external)
        for relative, raw in contents.items():
            path = LICENSES / relative
            if path.resolve() != path or (path.exists() and path.read_bytes() != raw):
                raise ValueError(f"Refusing to replace a different notice: {relative}")
            if not write and not path.is_file():
                raise ValueError(f"Missing notice: {relative}")
            if relative.startswith("rust/"):
                raw.decode("utf-8")
            added[path] = raw
        records[key] = record

    if write:
        for path, raw in added.items():
            if not path.exists():
                path.parent.mkdir(parents=True, exist_ok=True)
                with path.open("xb") as output:
                    output.write(raw)
    header = header.replace("Rust dependencies: locked Windows x64 and ARM64 GUI graphs, including CLI core and build dependencies.",
                            HEADER)
    updated = header + SEPARATOR + "".join(records[key] for key in sorted(records))
    inventory = notice_inventory(updated, packages)
    needed = {name.strip() for line in inventory.decode("utf-8").splitlines()
              if line.strip().startswith("Notices: rust/") for name in line.split("Notices: ", 1)[1].split(",")}
    # Existing salzweg and zune notices also contain the crate's original
    # declaration and README alongside their listed license texts.
    for name, version in packages:
        for filename in ("Cargo.toml.orig", "README.md"):
            relative = f"rust/{name}-{version}/{filename}"
            if (LICENSES / relative).is_file():
                needed.add(relative)
    needed.add("rav1e-0.7.1/PATENTS")
    summaries = {MASTER: updated, LICENSES / "native-rust-crates.sha256": "".join(crate_sums),
                 LICENSES / "native-rust-files.sha256": "".join(
                     f"{sha(LICENSES / name)}  {name}\n" for name in sorted(needed))}
    for file, text in summaries.items():
        if write:
            file.write_text(text, encoding="utf-8", newline="\n")
        if file.read_bytes() != text.encode("utf-8"):
            raise ValueError(f"Stale native inventory or checksum list: {file.name}")
    print(f"Verified {len(packages)} dependency versions, {len(locked)} .crate hashes, "
          f"{len(needed)} notice files and {len(external)} supplemental records")
    return inventory


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="Add missing notices and regenerate indexes")
    options = parser.parse_args()
    verify(dependency_graph(offline=True), write=options.write)
