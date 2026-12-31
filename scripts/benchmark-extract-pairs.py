"""Compare two or three qzip.exe builds on ordinary files, including startup and exit.

Generate a reusable, disposable corpus with --prepare-only --corpus DIR --sevenzip
7z.exe [--rar Rar.exe]. To reuse it pass --corpus DIR --base OLD --candidate NEW
--receipt RESULT.json. Without --corpus all generated files are temporary.
Use --smart to include layout planning. Requires Python 3.11 or newer.
Opt into --cases project.zip,project.7z,project.rar to test the public source
snapshot (requires the Git object below, including in a shallow checkout).
Use --previous PREV to rotate all three builds through each timing position.
Extra cases include large-blocks.7z/.rar, large-solid.rar, large-deflate64.zip
and tree.zip/.7z/.rar. Use --include README.md with the catalog ZIP cases to
extract just one file from the same corpus used for complete extraction.
The -max.zip cases use Deflate level 9 with the ZIP maximum-compression flag.
"""

import argparse
import binascii
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import random
import shutil
import statistics
import struct
import subprocess
import tempfile
import time
import zipfile


CASES = ("small.zip", "small.7z", "small.rar", "mixed.zip", "mixed.7z",
         "mixed-solid.7z", "mixed.rar", "single.zip", "single.7z", "single.rar",
         "large.zip", "large.7z", "large.rar")
PROJECT_CASES = ("project.zip", "project.7z", "project.rar")
EXTRA_CASES = ("large-blocks.7z", "large-blocks.rar", "large-solid.rar", "large-deflate64.zip",
               "tree.zip", "tree.7z", "tree.rar",
               "numeric.zip", "numeric.7z", "numeric.rar",
               "planes.zip", "planes.7z", "planes.rar", "planes-blocks.7z",
               "medium.zip", "medium.7z", "medium.rar", "large-max.zip", "planes-max.zip")
CATALOG_CASES = ("catalog-bzip2.zip", "catalog-deflate64.zip", "catalog-max.zip", "catalog.zip")
ALL_CASES = CASES + PROJECT_CASES + EXTRA_CASES + CATALOG_CASES
PROJECT_COMMIT = "997f2c57f1109f87be671ded722e34452bd3aa05"
PROJECT_PATHS = ("qzip-rs/src", "qzip-rs/vendor", "qzip-gui/src", "qzip-gui/frontend",
                 "docs", "assets", "runtime/nanazip")


def family(name):
    return name.split(".")[0].split("-")[0]


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def payloads(group):
    rng = random.Random(78219)
    if group == "project":
        snapshot = subprocess.check_output(
            ["git", "archive", "--format=zip", PROJECT_COMMIT, *PROJECT_PATHS],
            cwd=Path(__file__).resolve().parents[1], timeout=60)
        with zipfile.ZipFile(io.BytesIO(snapshot)) as archive:
            for member in archive.infolist():
                if not member.is_dir():
                    yield "payload/" + member.filename, archive.read(member)
    elif group == "catalog":
        yield "README.md", b"Package documentation\n"
        data = b'{"app":"Module","icon":"home","page":"Overview"}\n' * 4
        for i in range(4096):
            yield f"packages/module-{i:05}/dist/locales/en/strings.json", data
    elif group in ("numeric", "planes"):
        # 16 or 64 independent 4096 x 2048 little-endian uint16 arrays of
        # simulated 12-bit measurements, stressing entropy decoding and I/O.
        for i in range(16 if group == "numeric" else 64):
            data = bytearray(rng.randbytes(16 * 1024 * 1024))
            data[1::2] = data[1::2].translate(bytes(j & 15 for j in range(256)))
            yield f"payload/plane-{i:02}.raw", data
    elif group == "tree":
        # Generated component packages, revisiting each parent for each
        # extension. Both implicit ZIP folders and explicit directory records.
        for ext in ("js", "d.ts", "css"):
            for i in range(1536):
                yield f"payload/packages/component-{i:04}/dist/index.{ext}", (
                    f"/* component-{i:04} */\n".encode() * 35)
    elif group == "small":
        for i in range(1500):
            line = f"item={i:04} action=extract result=ok value=ordinary-text\n".encode()
            n = (1 + i % 5) * 1024
            yield f"payload/d{i % 48:02}/item-{i:04}.txt", (line * (n // len(line) + 1))[:n]
        yield "payload/empty.txt", b""
    else:
        count, blocks = {"mixed": (16, 64), "single": (1, 512), "large": (32, 128),
                         "medium": (256, 4)}[group]
        for i in range(count):
            data = bytearray()
            for j in range(blocks):
                line = f"record={i:03}/{j:04} status=OK operation=extract user=example\n".encode()
                data.extend((line * (40960 // len(line) + 1))[:40960])
                data.extend(rng.randbytes(24576))
            yield f"payload/part-{i:02}.bin", data


def reference(group, source=None):
    files = {}
    for name, data in payloads(group):
        if source is not None:
            path = source / name
            if not path.resolve().is_relative_to(source):
                raise ValueError("Invalid corpus member")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        files[name] = [len(data), hashlib.sha256(data).hexdigest()]
    return files


def run(command, cwd):
    env = dict(os.environ, TEMP=str(cwd), TMP=str(cwd), APPDATA=str(cwd), LOCALAPPDATA=str(cwd))
    env.pop("OPEN_ARCHIVE_PROFILE", None)
    start = time.perf_counter_ns()
    child = subprocess.run(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                           capture_output=True, timeout=300,
                           creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    elapsed = (time.perf_counter_ns() - start) / 1e6
    if child.returncode:
        tail = (child.stdout + child.stderr)[-1800:].decode(errors="replace")
        raise RuntimeError(f"{command[0]} exited with {child.returncode}: {tail}")
    return round(elapsed, 3)


def archive_info(path):
    with path.open("rb") as stream:
        magic = stream.read(8)
    signatures = {".zip": b"PK\x03\x04", ".7z": b"7z\xbc\xaf\x27\x1c",
                  ".rar": b"Rar!\x1a\x07\x01\x00"}
    if not magic.startswith(signatures[path.suffix]):
        raise ValueError(f"Unexpected archive format: {path.name}")
    return {"packed_bytes": path.stat().st_size, "sha256": sha(path)}


def write_zip_payloads(archive, group):
    method = zipfile.ZIP_BZIP2 if archive.name == "catalog-bzip2.zip" else zipfile.ZIP_DEFLATED
    maximum = archive.name.endswith("-max.zip")
    with zipfile.ZipFile(archive, "x") as z:
        for name, data in payloads(group):
            z.writestr(zipfile.ZipInfo(name), data, compress_type=method,
                       compresslevel=9 if maximum else 6)
        members = z.infolist()
    if maximum:
        # zipfile writes level-9 Deflate with the normal flag. Set general-purpose
        # bits 1–2 to 01 (Maximum) in both headers of our classic, commentless ZIP.
        with archive.open("r+b") as stream:
            end = stream.seek(-22, os.SEEK_END)
            eocd = stream.read(22)
            if eocd[:4] != b"PK\x05\x06" or eocd[-2:] != b"\x00\x00":
                raise ValueError("Unexpected ZIP end record")
            central, = struct.unpack_from("<I", eocd, 16)
            for member in members:
                stream.seek(member.header_offset)
                local = stream.read(30)
                stream.seek(central)
                header = stream.read(46)
                if local[:4] != b"PK\x03\x04" or header[:4] != b"PK\x01\x02":
                    raise ValueError("Unexpected ZIP header")
                for offset, flag in ((member.header_offset + 6, local[6]), (central + 8, header[8])):
                    stream.seek(offset)
                    stream.write(bytes([(flag & ~0x06) | 0x02]))
                central += 46 + sum(struct.unpack_from("<HHH", header, 28))
            if central != end:
                raise ValueError("Unexpected ZIP directory length")


def prepare(args, cases, corpus, scratch):
    corpus.mkdir(exist_ok=True)
    if any(corpus.iterdir()):
        raise ValueError("Preparing a corpus requires a new or empty directory")
    archives, trees = {}, {}
    for group in dict.fromkeys(map(family, cases)):
        with tempfile.TemporaryDirectory(dir=scratch) as folder:
            source = Path(folder)
            needs_files = any(family(n) == group and not n.endswith("-max.zip")
                              and (group != "catalog" or n == "catalog-deflate64.zip") for n in cases)
            trees[group] = reference(group, source if needs_files else None)
            for name in cases:
                if family(name) != group:
                    continue
                archive = scratch / name
                if name == "catalog-deflate64.zip":
                    # List only files so all four catalogs have implicit directories.
                    (source / "members.txt").write_text(
                        "\n".join(trees[group]) + "\n", encoding="utf-8")
                    run([args.sevenzip, "a", "-tzip", "-mx=5", "-mmt=2", "-mm=Deflate64",
                         "-scsUTF-8", archive, "@members.txt"], source)
                elif group == "catalog" or name.endswith("-max.zip"):
                    write_zip_payloads(archive, group)
                elif name in ("project.zip", "large-deflate64.zip"):
                    method = ["-mm=Deflate64"] if name == "large-deflate64.zip" else []
                    run([args.sevenzip, "a", "-tzip", "-mx=5", "-mmt=2", *method, archive, "payload"], source)
                elif name.endswith(".zip"):
                    with zipfile.ZipFile(archive, "x", zipfile.ZIP_DEFLATED, compresslevel=6) as z:
                        for relative in trees[group]:
                            z.write(source / relative, relative)
                elif name.endswith(".7z"):
                    independent = ("mixed.7z", "large.7z", "numeric.7z", "planes.7z", "medium.7z")
                    solid = "-ms=off" if name in independent else "-ms=on"
                    if name in ("large-blocks.7z", "planes-blocks.7z"):
                        solid = "-ms=2f"
                    level = "-mx=5" if group == "project" else "-mx=3"
                    run([args.sevenzip, "a", "-t7z", level, "-mmt=2", solid,
                         archive, "payload"], source)
                else:
                    solid = {"large-blocks.rar": "-s2", "large-solid.rar": "-s"}.get(name, "-s-")
                    run([args.rar, "a", "-cfg-", "-idq", "-m3", "-mt2", solid,
                         archive, "payload"], source)
                archives[name] = archive_info(archive)
                with archive.open("rb") as src, (corpus / name).open("xb") as dst:
                    shutil.copyfileobj(src, dst)
                archive.unlink()
                print(f"Prepared {name}", flush=True)
    with (corpus / "manifest.json").open("x", encoding="utf-8") as stream:
        json.dump({"version": 1, "archives": archives, "trees": trees}, stream, sort_keys=True)


def check_catalog(path):
    # A selected run never sees unselected files in its output. Verify the
    # complete source inventory and compression method before starting timers.
    method = {"catalog-bzip2.zip": zipfile.ZIP_BZIP2, "catalog-deflate64.zip": 9}.get(
        path.name, zipfile.ZIP_DEFLATED)
    expected = dict(payloads("catalog"))
    with zipfile.ZipFile(path) as z:
        for entry in z.infolist():
            data = expected.pop(entry.filename, None)
            # 7-Zip can choose Store for a README smaller than its encoded form.
            stored_readme = method == 9 and entry.filename == "README.md" and entry.compress_type == 0
            if (data is None or entry.file_size != len(data) or entry.CRC != binascii.crc32(data)
                    or (entry.compress_type != method and not stored_readme)
                    or (path.name == "catalog-max.zip" and entry.flag_bits & 0x06 != 0x02)):
                raise ValueError(f"Unexpected catalog member: {path.name} {entry.filename}")
    if expected:
        raise ValueError(f"Incomplete catalog: {path.name}")


def load_corpus(corpus):
    manifest = json.loads((corpus / "manifest.json").read_text(encoding="utf-8"))
    archives, trees = manifest["archives"], manifest["trees"]
    if (manifest["version"] != 1 or not archives or not set(archives) <= set(ALL_CASES)
            or set(trees) != set(map(family, archives))
            or {p.name for p in corpus.iterdir()} != set(archives) | {"manifest.json"}):
        raise ValueError("Invalid corpus manifest or unexpected directory contents")
    for group, files in trees.items():
        if files != reference(group):
            raise ValueError(f"Unexpected reference tree for {group}")
    for name, metadata in archives.items():
        if metadata != archive_info(corpus / name):
            raise ValueError(f"Archive does not match manifest: {name}")
        if name in CATALOG_CASES:
            check_catalog(corpus / name)
    return archives, trees


def measure(name, corpus, scratch, binaries, rounds, metadata, expected, smart, include):
    archive = corpus / name
    source_info = metadata
    if include is not None:
        metadata = {**metadata, "archive_files": len(expected),
                    "archive_unpacked_bytes": sum(item[0] for item in expected.values()),
                    "selected_sha256": expected[include][1]}
        expected = {include: expected[include]}
    directories = {p.as_posix() for path in expected for p in Path(path).parents if p != Path(".")}
    pairs = []
    for i in range(rounds + 1):
        pair = {}
        order = list(binaries)
        offset = i % len(order)
        for role in order[offset:] + order[:offset]:
            with tempfile.TemporaryDirectory(dir=scratch) as folder:
                root = Path(folder)
                output = root / "out"
                command = [binaries[role], "extract", archive, output]
                if smart:
                    command.append("--smart")
                if include is not None:
                    command.extend(["--include", include])
                pair[role] = run(command, root)
                if smart:
                    if {p.name for p in output.iterdir()} != {archive.stem}:
                        raise RuntimeError(f"{name}: unexpected smart extraction layout")
                    output /= archive.stem
                files, dirs = {}, set()
                for path in output.rglob("*"):
                    key = path.relative_to(output).as_posix()
                    if path.is_dir():
                        dirs.add(key)
                    else:
                        files[key] = [path.stat().st_size, sha(path)]
                if files != expected or dirs != directories or archive_info(archive) != source_info:
                    raise RuntimeError(f"{name} {role} round {i}: source or output mismatch")
        pairs.append(pair)
    warmup = pairs.pop(0)
    medians = {role: statistics.median(pair[role] for pair in pairs) for role in binaries}
    speedup = medians["base"] / medians["candidate"]
    times = " -> ".join(f"{value:.3f}" for value in medians.values())
    print(f"{name}: {times} ms ({speedup:.3f}x)", flush=True)
    delta = ({"speedup_vs_previous": medians["previous"] / medians["candidate"]}
             if "previous" in medians else {})
    return {**metadata, "files": len(expected), "directories": len(directories),
            "output_bytes": sum(item[0] for item in expected.values()),
            "tree_sha256": hashlib.sha256(json.dumps(expected, sort_keys=True).encode()).hexdigest(),
            "warmup_ms": warmup, "pairs_ms": pairs, "medians_ms": medians, "speedup": speedup, **delta}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("base", "previous", "candidate", "sevenzip", "rar", "work-dir"):
        parser.add_argument("--" + option, type=lambda path: Path(path).resolve(strict=True))
    parser.add_argument("--receipt", type=Path)
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--cases", type=lambda names: [n.strip() for n in names.split(",")])
    parser.add_argument("--prepare-only", action="store_true")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--smart", action="store_true")
    mode.add_argument("--include", help="extract one exact file present in every requested case")
    parser.add_argument("--corpus", type=lambda path: Path(path).resolve())
    args = parser.parse_args()
    if args.prepare_only and not args.corpus:
        parser.error("--prepare-only requires --corpus")
    if not args.prepare_only and not (args.base and args.candidate and args.receipt):
        parser.error("--base, --candidate and --receipt are required for measurement")
    if args.rounds < 1 or (args.receipt and args.receipt.exists()):
        parser.error("Use positive --rounds and a new --receipt path")
    if args.cases and (not set(args.cases) <= set(ALL_CASES) or len(set(args.cases)) != len(args.cases)):
        parser.error("Select distinct cases from " + ", ".join(ALL_CASES))
    with tempfile.TemporaryDirectory(prefix="qz-pairs-", dir=args.work_dir) as folder:
        scratch = Path(folder).resolve()
        corpus = args.corpus or scratch / "corpus"
        if args.prepare_only or not args.corpus:
            cases = args.cases or [n for n in CASES if args.rar or not n.endswith(".rar")]
            if set(cases).intersection(("project.zip", "large-deflate64.zip", "catalog-deflate64.zip")) and not args.sevenzip:
                parser.error("Missing --sevenzip for ZIP made with 7-Zip")
            for ext, tool in ((".7z", args.sevenzip), (".rar", args.rar)):
                if not tool and any(n.endswith(ext) for n in cases):
                    parser.error(f"Missing archiver for {ext}")
            prepare(args, cases, corpus, scratch)
        archives, trees = load_corpus(corpus)
        if args.prepare_only:
            return
        cases = args.cases or [n for n in ALL_CASES if n in archives]
        if not cases or not set(cases) <= set(archives):
            parser.error("Requested cases missing from corpus")
        if args.include is not None and any(args.include not in trees[family(n)] for n in cases):
            parser.error("--include must match a file in every requested case")
        binaries = {"base": args.base}
        if args.previous:
            binaries["previous"] = args.previous
        binaries["candidate"] = args.candidate
        report = {"platform": platform.platform(), "rounds": args.rounds, "smart": args.smart,
                  "include": args.include,
                  "binaries": {role: sha(path) for role, path in binaries.items()},
                  "shared_apps": {role: sha(path.with_name("qing_zip_app.dll"))
                                  for role, path in binaries.items() if path.with_name("qing_zip_app.dll").is_file()},
                  "workers": {role: sha(path.with_name(f"{path.stem}-worker.exe"))
                              for role, path in binaries.items() if path.with_name(f"{path.stem}-worker.exe").is_file()},
                  "timing": "CLI launch to exit, new output directory, SHA-256 checks outside timer",
                  "order": "warmup in listed binary order, then rotate left by one per round",
                  "cases": {}}
        for name in cases:
            report["cases"][name] = measure(name, corpus, scratch, binaries, args.rounds,
                                            archives[name], trees[family(name)], args.smart, args.include)
        with args.receipt.open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2)


if __name__ == "__main__":
    main()
