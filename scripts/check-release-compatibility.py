"""Verify the installed CLI against independent Windows archive tools on ordinary files.

Supply --sevenzip from a separate 7-Zip installation and --tar from Windows.
An optional --rar50 directory in the Apache-2.0 rars 0.11.0 test corpus adds
published solid, encrypted and modern split RAR fixtures (fixed hashes below).
The receipt records every case, even if an earlier case fails.
"""

import argparse
import binascii
import gzip
import io
import hashlib
import json
import os
from pathlib import Path
import platform
import random
import runpy
import shutil
import struct
import subprocess
import tarfile
import tempfile
import zipfile

shared = runpy.run_path(str(Path(__file__).with_name("check-archive-interop.py")))
manifest, file_digest, require = (shared[key] for key in ("manifest", "file_digest", "require"))
FIXTURES = Path(__file__).resolve().parents[1] / "qzip-rs/tests/fixtures"
KEY = "archive-interop-fixture"
RARS = {
    "encrypted_multivol.part1.rar": "42d34a0faf35b9c057e252de0719eef6b38a37dbabb8a6c5459fec3bef6f1f1c",
    "encrypted_multivol.part2.rar": "89eb4825bddb9daff2674ea833fb8d47f77f77049b8d349ad35f95c61041b787",
    "encrypted_multivol.part3.rar": "d0503ee1b3b81009d50c9d5524685f60f4e2b73b6c9e3ac2a0f05645dc040222",
    "solid.rar": "9cfd4aee0a82ff825b65cb348daf0970af683a6092fd9ae937f96a47780a1bf3",
    "header_encrypted.rar": "52b27e973012de863d431f40001a86bf16e538e04c718bcee398b3339b6caf86",
    "multivol.part1.rar": "daf44e40f3e69f8b6d9f47c690075090defdc32ab5c55cc8c98b013f422cd35a",
    "multivol.part2.rar": "44fc4604f7378b7fac88ecdc9fcfcd40635565d78f31e82c4d07603a41d8b0ec",
    "multivol.part3.rar": "420be4eaab3db5b109f12025c786d94ff11a0aba6007c156fd4caa56f8d99624",
}


def run(program, *args, cwd, secret=None, expect_error=False, env=None):
    result = subprocess.run([program, *map(str, args)], cwd=cwd, capture_output=True,
                            input=(secret + "\n").encode() if secret is not None else b"",
                            timeout=120, env=env, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    out = result.stdout.decode("utf-8", errors="replace")
    errors = result.stderr.decode("utf-8", errors="replace")
    if expect_error:
        require(result.returncode == 1 and errors.strip(),
                f"{program.name} {args[0]} failed to report a handled error ({result.returncode})")
        return errors.strip()
    require(result.returncode == 0, f"{program.name} {args[0]} ({result.returncode}): {errors[-800:]} {out[-200:]}")
    return out


def qing(cli, action, *args, work, secret=None, expect_error=False):
    options = ["--password-stdin"] if secret is not None else []
    output = run(cli, action, *args, *options, cwd=work, secret=secret, expect_error=expect_error)
    return output if expect_error else json.loads(output)


def fingerprints(paths):
    return {p.name: file_digest(p) for p in paths}


def system_tar_names():
    # Windows bsdtar converts PAX paths through the active ANSI code page.
    # Exercise non-ASCII names understood by the reference tool. The separate
    # Unicode interchange cases always exercise names outside a single code page.
    for names in (("中文", "重复", "长文件名", "空目录"), ("café", "résumé", "élégant", "vidé"),
                  ("данные", "копия", "длинное", "пусто"), ("a", "repeated", "long-name", "empty-dir")):
        try:
            for name in names:
                name.encode("mbcs")
        except UnicodeEncodeError:
            continue
        return names
    raise RuntimeError("Unable to select filenames for the system tar reference")


def source_tree(parent):
    folder, duplicate, long_stem, empty = system_tar_names()
    root = parent / "inputs"
    package = root / "sample"
    shared["add_file"](package, f"{folder}/{duplicate}.txt", "普通文件\n".encode() * 35)
    shared["add_file"](package, f"second/{duplicate}.txt", b"another directory and different content")
    shared["add_file"](package, (long_stem * (101 // len(long_stem.encode()) + 1)) + ".txt", b"a Unicode TAR name exceeding 100 UTF-8 bytes")
    shared["add_file"](package, "empty.bin", b"")
    shared["add_file"](package, "seeded.bin", random.Random(130).randbytes(160 * 1024))
    (package / empty).mkdir()
    for p in sorted(root.rglob("*"), reverse=True):
        os.utime(p, (1704067200, 1704067200))
    return root, package, manifest(root)


def verify_read(cli, archive, work, expected, secret=None):
    listing = qing(cli, "list", archive, work=work, secret=secret)["entries"]
    # Some formats include an explicit root or rely on implicit directories.
    listed = [e["name"].replace("\\", "/").removeprefix("./") for e in listing if not e["is_dir"]]
    require(sorted(listed) == sorted(k for k, v in expected.items() if v is not None),
            f"Wrong file listing: {listed}")
    require(qing(cli, "test", archive, work=work, secret=secret)["valid"] is True, "test did not validate archive")
    destination = work / "extracted"
    qing(cli, "extract", archive, destination, work=work, secret=secret)
    require(manifest(destination) == expected, "Extracted directory tree or file SHA-256 differs")
    return {"file_count": len(listed), "output_manifest": expected}


def seven_extract(seven, archive, dest, secret=None):
    options = ["-p" + secret] if secret else []
    run(seven, "x", "-y", "-bb0", "-bd", "-sccUTF-8", *options, "-o" + str(dest), archive, cwd=dest.parent)
    return manifest(dest)


def missing_then_restore(cli, paths, work, secret=None):
    require(len(paths) > 1, "Expected multipart fixture")
    missing = paths[1]
    held = work / "held-volume"
    missing.rename(held)
    try:
        diagnostic = qing(cli, "test", paths[0], work=work, secret=secret, expect_error=True)
    finally:
        held.rename(missing)
    return {"omitted_volume": missing.name, "missing_volume_diagnostic": diagnostic}


def matrix(cli, seven, tar, powershell, zstd, rar50, workspace):
    src, package, expected = source_tree(workspace)
    cases = []

    def record(label, procedure):
        work = workspace / label
        work.mkdir()
        try:
            receipt = procedure(work)
            cases.append({"case": label, "passed": True, **receipt})
        except (OSError, KeyError, ValueError, RuntimeError, tarfile.TarError, subprocess.SubprocessError) as e:
            cases.append({"case": label, "passed": False, "error": str(e)})
        print(f"{label}: {'PASS' if cases[-1]['passed'] else cases[-1]['error']}", flush=True)

    def root_zip(work):
        source = work / "source"
        (source / "docs").mkdir(parents=True)
        (source / "report.txt").write_bytes(b"root")
        (source / "docs/test.txt").write_bytes(b"nested")
        archive = work / "daily.zip"
        run(tar, "-a", "-cf", archive, "-C", source, ".", cwd=work)
        before = file_digest(archive)
        expected_files = manifest(source)
        result = verify_read(cli, archive, work, expected_files)
        require(seven_extract(seven, archive, work / "reference") == expected_files, "Root ZIP reference differs")
        qing(cli, "extract", archive, work / "selected", "--include", "docs/test.txt", work=work)
        selected = manifest(work / "selected")
        require(selected == {k: v for k, v in expected_files.items() if k.startswith("docs")}, "Wrong selection")
        qing(cli, "extract", archive, work / "smart", "--smart", work=work)
        require(manifest(work / "smart/daily") == expected_files, "Wrong smart extraction")
        require(file_digest(archive) == before, "Original ZIP changed")
        return {**result, "archive_sha256": before, "selected": selected}

    record("windows-tar-zip-root", root_zip)

    def gz_member(name, data):
        stream = io.BytesIO()
        with gzip.GzipFile(filename=name, mode="wb", fileobj=stream, mtime=0) as writer:
            writer.write(data)
        return stream.getvalue()

    def sequence(work, kind):
        if kind == "tar":
            plain = work / "records.tar"
            folder = work / "inputs"
            folder.mkdir()
            (folder / "entry.txt").write_bytes(b"abc" * 1000)
            with tarfile.open(plain, mode="w", format=tarfile.USTAR_FORMAT) as writer:
                writer.add(folder / "entry.txt", arcname="entry.txt")
            data = plain.read_bytes()
            blocks = [data[:523], data[523:2077], data[2077:]]
            names, archive = ["records.tar"] * 3, work / "records.tar.gz"
            ref = manifest(folder)
        else:
            blocks = [b"Jan\n", b"February\n"]
            names, archive = ["daily.log", "daily.log" if kind == "same" else "part2.log"], work / "daily.log.gz"
            data = b"".join(blocks)
            ref = {names[0]: hashlib.sha256(data).hexdigest()}
        packed = b"".join(gz_member(name, chunk) for name, chunk in zip(names, blocks))
        require(gzip.decompress(packed) == data, "Bad independent GZip fixture")
        archive.write_bytes(packed)
        before = file_digest(archive)
        result = verify_read(cli, archive, work, ref)
        unpacked = seven_extract(seven, archive, work / "reference")
        require(list(unpacked.values()) == [hashlib.sha256(data).hexdigest()], "GZip reference differs")
        require(file_digest(archive) == before, "GZip changed")
        damaged = bytearray(packed)
        damaged[-8] ^= 1
        archive.write_bytes(damaged)
        qing(cli, "extract", archive, work / "damaged", work=work, expect_error=True)
        require(not manifest(work / "damaged"), "Damaged stream left final output")
        return {**result, "archive_sha256": before, "segments": len(blocks), "damaged_tail_rejected": True}

    for kind in ("same", "different", "tar"):
        record("gzip-sequence-" + kind, lambda work, kind=kind: sequence(work, kind))

    def inbound(work, kind):
        archive = work / ("external." + kind)
        if kind == "zip":
            with zipfile.ZipFile(archive, "x", zipfile.ZIP_DEFLATED) as z:
                for name in sorted(expected):
                    z.write(src / name, name)
        elif kind == "tar.gz":
            run(tar, "-czf", archive, "-C", src, ".", cwd=work)
        elif kind in ("tar.xz", "tar.bz2"):
            with tarfile.open(archive, "w:" + kind.rsplit(".", 1)[1], format=tarfile.PAX_FORMAT) as writer:
                writer.add(package, arcname=package.name)
        else:
            run(tar, "-cf", archive, "--format=7zip", "-C", src, package.name, cwd=work)
        before = file_digest(archive)
        result = verify_read(cli, archive, work, expected)
        require(file_digest(archive) == before, "Source archive changed")
        return {**result, "archive_sha256": before}

    for kind in ("zip", "tar.gz", "tar.xz", "tar.bz2", "7z"):
        record("external-to-qing-" + kind, lambda work, kind=kind: inbound(work, kind))

    def mixed_names(work):
        # zipfile normally sets EFS for every non-ASCII name. Select each
        # name's on-disk bytes to represent older ZIP writers faithfully.
        class LegacyName(zipfile.ZipInfo):
            def __init__(self, name, encoded):
                super().__init__(name)
                self.encoded = encoded

            def _encodeFilenameFlags(self):
                return self.encoded, self.flag_bits

        archive = work / "mixed.zip"
        legacy = LegacyName("café.txt", "café.txt".encode("cp437"))
        utf8 = legacy.filename.encode("utf-8")
        legacy.extra = struct.pack("<HHBI", 0x7075, 5 + len(utf8), 1, binascii.crc32(legacy.encoded)) + utf8
        neighbor = LegacyName("报告.txt", "报告.txt".encode("utf-8"))
        expected_names = {}
        with zipfile.ZipFile(archive, "x") as writer:
            for item in (legacy, neighbor):
                payload = ("Content for " + item.filename).encode()
                writer.writestr(item, payload)
                expected_names[item.filename] = hashlib.sha256(payload).hexdigest()
        before = file_digest(archive)
        result = verify_read(cli, archive, work, expected_names)
        require(file_digest(archive) == before, "Reading mixed-name ZIP changed archive")
        return {**result, "archive_sha256": before}

    record("zip-infozip-name-with-unflagged-utf8", mixed_names)

    def zstd_archive(work, suffix):
        archive = work / ("external." + suffix)
        if zstd:
            plain = work / "oracle.tar"
            run(tar, "-cf", plain, "-C", src, ".", cwd=work)
            run(zstd, "-q", "-o", archive, plain, cwd=work)
        else:
            run(tar, "--zstd", "-cf", archive, "-C", src, ".", cwd=work)
        before = file_digest(archive)
        result = verify_read(cli, archive, work, expected)
        selected = f"sample/second/{system_tar_names()[1]}.txt"
        destination = work / "selected"
        qing(cli, "extract", archive, destination, "--include", selected, work=work)
        want = {selected: expected[selected], "sample/second": None, "sample": None}
        require(manifest(destination) == want, "TAR.ZST selected extraction returned other files or wrong data")
        require(file_digest(archive) == before, "Reading TAR.ZST changed archive")
        return {**result, "archive_sha256": before, "selected_file": selected}

    for suffix in ("tar.zst", "tzst"):
        record("external-to-qing-" + suffix, lambda work, suffix=suffix: zstd_archive(work, suffix))

    def edit_unicode_tar(work):
        archive = work / "shared.tar"
        original = "报告.txt"
        addition = "새파일.txt"
        renamed = "данные.txt"
        output = {}
        for name in (original, addition):
            (work / name).write_bytes(("content " + name).encode())
        qing(cli, "create", archive, work / original, work=work)
        qing(cli, "add", archive, work / addition, work=work)
        qing(cli, "rename", archive, original, renamed, work=work)
        for name, source in ((renamed, original), (addition, addition)):
            with tarfile.open(archive, "r:") as reader:
                member = reader.getmember(name)
                require(member.pax_headers.get("path") == name, "Missing portable PAX path for " + name)
                require(reader.extractfile(member).read() == (work / source).read_bytes(), "Changed TAR payload")
                output[name] = file_digest(work / source)
        require(seven_extract(seven, archive, work / "independent") == output, "7-Zip edit round trip differs")
        qing(cli, "delete", archive, addition, work=work)
        return verify_read(cli, archive, work, {renamed: output[renamed]})

    record("unicode-tar-create-add-rename-delete", edit_unicode_tar)

    def edit_external_pax(work):
        archive = work / "python.tar"
        payload = work / "existing.txt"
        payload.write_bytes(b"independent PAX timestamp")
        with tarfile.open(archive, "w", format=tarfile.PAX_FORMAT) as writer:
            member = writer.gettarinfo(str(payload), arcname=payload.name)
            member.pax_headers["mtime"] = "1701000000.375"
            with payload.open("rb") as source:
                writer.addfile(member, source)
        # Compare actual serialized headers. gettarinfo() may still have the
        # local filesystem's file-type bits before the TAR writer masks them.
        with tarfile.open(archive, "r:") as reader:
            original = reader.getmember(payload.name)
        extra = work / "追加.txt"
        extra.write_bytes(b"new member")
        qing(cli, "add", archive, extra, work=work)
        with tarfile.open(archive, "r:") as reader:
            old = reader.getmember(payload.name)
            require(old.mtime == 1701000000.375, "Lost original fractional PAX timestamp")
            require((old.mode, old.uid, old.gid, old.uname, old.gname, old.type) ==
                    (original.mode, original.uid, original.gid, original.uname, original.gname, original.type),
                    "Lost original TAR permission or ownership fields")
        return verify_read(cli, archive, work, {p.name: file_digest(p) for p in (payload, extra)})

    record("edit-external-tar-preserves-pax-mtime", edit_external_pax)

    def raw_zstd(work):
        name = "ordinary.txt"
        payload = b"This is a single file, with no TAR wrapper.\n" * 65
        (work / name).write_bytes(payload)
        archive = work / (name + ".zst")
        if zstd:
            run(zstd, "-q", "-o", archive, work / name, cwd=work)
        else:
            run(tar, "--format=raw", "--zstd", "-cf", archive, name, cwd=work)
        before = file_digest(archive)
        result = verify_read(cli, archive, work, {name: hashlib.sha256(payload).hexdigest()})
        require(file_digest(archive) == before, "Reading single-file Zstd changed archive")
        return {**result, "archive_sha256": before}

    record("standalone-zstd-stream", raw_zstd)

    def dotnet_zip(work):
        archive = work / "dotnet.zip"
        env = {**os.environ, "QZ_MATRIX_SRC": str(package), "QZ_MATRIX_ZIP": str(archive)}
        load = "$ErrorActionPreference='Stop';Add-Type -AssemblyName System.IO.Compression.FileSystem;"
        run(powershell, "-NoProfile", "-NonInteractive", "-Command", load +
            "[IO.Compression.ZipFile]::CreateFromDirectory($env:QZ_MATRIX_SRC,$env:QZ_MATRIX_ZIP,'Optimal',$true)",
            cwd=work, env=env)
        before = file_digest(archive)
        result = verify_read(cli, archive, work, expected)
        require(file_digest(archive) == before, "Reading .NET ZIP changed archive")
        created = work / "qing.zip"
        qing(cli, "create", created, package, "--format", "zip", work=work)
        dest = work / "from-qing"
        env.update(QZ_MATRIX_ZIP=str(created), QZ_MATRIX_OUT=str(dest))
        run(powershell, "-NoProfile", "-NonInteractive", "-Command", load +
            "[IO.Compression.ZipFile]::ExtractToDirectory($env:QZ_MATRIX_ZIP,$env:QZ_MATRIX_OUT)",
            cwd=work, env=env)
        require(manifest(dest) == expected, "Windows .NET extraction differs")
        return {**result, "archives_sha256": fingerprints([archive, created])}

    record("windows-dotnet-zip-both-directions", dotnet_zip)

    def old_dotnet_name(work, label):
        name = label + ".txt"
        archive = work / "legacy.zip"
        source = work / "inputs"
        source.mkdir()
        (source / name).write_bytes(b"original")
        env = {**os.environ, "QZ_MATRIX_SRC": str(source), "QZ_MATRIX_ZIP": str(archive)}
        run(powershell, "-NoProfile", "-NonInteractive", "-Command",
            "$ErrorActionPreference='Stop';Add-Type -AssemblyName System.IO.Compression.FileSystem;"
            "[IO.Compression.ZipFile]::CreateFromDirectory($env:QZ_MATRIX_SRC,$env:QZ_MATRIX_ZIP,"
            "'Optimal',$false,[Text.Encoding]::GetEncoding(936))", cwd=work, env=env)
        before = file_digest(archive)
        with zipfile.ZipFile(archive) as reader:
            entry, = reader.infolist()
            require(not (entry.flag_bits & 0x800) and not entry.extra
                    and entry.filename.encode("cp437") == name.encode("gbk"), "Not a plain CP936 fixture")
        expected = manifest(source)
        # These two legitimate GBK pairs also form legal UTF-8. A third
        # non-UTF-8 name is explicitly decoded, independent of the system ACP.
        if label in ("图片", "目录"):
            verify_read(cli, archive, work, expected)
        explicit = qing(cli, "list", archive, "--codepage", "936", work=work)["entries"]
        require([item["name"] for item in explicit] == [name], "Incorrect explicit CP936 listing")
        qing(cli, "extract", archive, work / "selected", "--codepage", "936", "--include", name, work=work)
        require(manifest(work / "selected") == expected, "Incorrect CP936 selected extraction")
        require(file_digest(archive) == before, "Reading CP936 ZIP changed archive")
        return {"archive_sha256": before, "auto_checked": label in ("图片", "目录"), "output_manifest": expected}

    for stem, label in (("pictures", "图片"), ("folder", "目录"), ("report", "报告")):
        record("windows-dotnet-936-" + stem, lambda work, label=label: old_dotnet_name(work, label))

    def outbound(work, kind):
        suffix = {"tgz": "tar.gz", "txz": "tar.xz", "tbz2": "tar.bz2", "tzst": "tar.zst"}.get(kind, kind)
        archive = work / ("qing." + suffix)
        qing(cli, "create", archive, package, "--format", kind, work=work)
        reference = work / "reference"
        reference.mkdir()
        to_read = archive
        if kind == "tzst":
            with archive.open("rb") as stream:
                require(stream.read(4) == bytes.fromhex("28 b5 2f fd"), "Output has no Zstd frame")
            if zstd:
                to_read = work / "verified.tar"
                run(zstd, "-dq", archive, "-o", to_read, cwd=work)
        run(tar, "-xf", to_read, "-C", reference, cwd=work)
        require(manifest(reference) == expected, "Independent libarchive extraction differs")
        if kind == "zip":
            with zipfile.ZipFile(archive) as z:
                require(z.testzip() is None, "Python ZIP CRC verification failed")
        return {"archive_sha256": file_digest(archive), "output_manifest": expected}

    for kind in ("zip", "7z", "tar", "tgz", "txz", "tbz2", "tzst"):
        record("qing-to-libarchive-" + kind, lambda work, kind=kind: outbound(work, kind))

    def mixed_projection(work):
        archive = work / "mixed.zip"
        private = work / "private.txt"
        private.write_bytes(b"only for authenticated selections")
        key = os.urandom(16).hex()
        qing(cli, "create", archive, private, "--format", "zip", work=work, secret=key)
        with zipfile.ZipFile(archive, "a") as z:
            z.writestr("take?.txt", b"public")
            z.writestr("nested/one.txt", b"child")
            z.writestr("untouched.txt", b"untouched")
        before = file_digest(archive)
        listing = json.loads(run(cli, "json", cwd=work, secret=json.dumps({
            "operation": "list", "path": str(archive), "detect_header_encryption": True,
            "capture_revision": True, "options": {"password": "stale-fixture-password"}
        })))
        require(not listing["header_encrypted"] and listing["archive_revision"], "Missing readable inventory")
        require([row["name"] for row in listing["entries"] if row["encrypted"]] == ["private.txt"],
                "Private member not identified")
        outputs = {}
        public = ["take?.txt", "nested/"]
        for name, selected, password, denied in (
            ("public", public, None, False),
            ("private-locked", ["private.txt"], None, True),
            ("mixed-locked", public + ["private.txt"], None, True),
            ("mixed-wrong", public + ["private.txt"], "incorrect", True),
            ("mixed-ok", public + ["private.txt"], key, False),
        ):
            target = work / name
            request = {"operation": "extract", "path": str(archive), "dest": str(target),
                       "allow_unencrypted_projection": password is None, "require_selection": True,
                       "options": {"selected": selected, "password": password, "overwrite": "error",
                                   "reviewed_archive": listing["archive_revision"]}}
            run(cli, "json", cwd=work, secret=json.dumps(request), expect_error=denied)
            actual = {p.relative_to(target).as_posix(): p.read_bytes() for p in target.rglob("*") if p.is_file()}
            wanted = {} if denied else {"take_.txt": b"public", "nested/one.txt": b"child"}
            if name == "mixed-ok":
                wanted["private.txt"] = private.read_bytes()
            require(actual == wanted, f"Unexpected projected files for {name}: {list(actual)}")
            outputs[name] = {n: hashlib.sha256(v).hexdigest() for n, v in actual.items()}
        require(before == file_digest(archive), "Input changed during projection")
        return {"archive_before_and_after": before, "file_digests": outputs}

    record("mixed-encryption-selected-exports", mixed_projection)

    def encrypted(work, kind, producer):
        archive = work / ("encrypted." + kind)
        if producer == "qing":
            encryption = ["--encryption", "AES256"] if kind == "zip" else ["--header-encryption"]
            qing(cli, "create", archive, package, "--format", kind, *encryption, work=work, secret=KEY)
        else:
            encryption = ["-mem=AES256"] if kind == "zip" else ["-mhe=on", "-ms=on"]
            run(seven, "a", "-t" + kind, "-p" + KEY, *encryption, archive, package.name, cwd=src)
        before = file_digest(archive)
        wrong = qing(cli, "test", archive, work=work, secret="incorrect-fixture", expect_error=True)
        retry = work / "password-retry"
        retry.mkdir()
        sentinel = retry / "pre-existing.txt"
        sentinel.write_bytes(b"keep this existing file")
        failed_extract = qing(cli, "extract", archive, retry, work=work, secret="incorrect-fixture", expect_error=True)
        require(sentinel.read_bytes() == b"keep this existing file", "Incorrect password changed user's file")
        qing(cli, "extract", archive, retry, "--overwrite", "overwrite", work=work, secret=KEY)
        require(manifest(retry) == {**expected, sentinel.name: file_digest(sentinel)}, "Password retry output differs")
        require(sentinel.read_bytes() == b"keep this existing file", "Restored password changed user's file")
        require(seven_extract(seven, archive, work / "reference", KEY) == expected, "Independent decryption differs")
        result = verify_read(cli, archive, work, expected, KEY)
        require(file_digest(archive) == before, "Password retry changed source")
        return {**result, "wrong_password_diagnostic": wrong, "wrong_password_extract_diagnostic": failed_extract,
                "password_retry_same_destination": True, "archive_sha256": before}

    for fmt in ("zip", "7z"):
        for producer in ("qing", "7zip"):
            record(producer + "-encrypted-" + fmt,
                   lambda work, fmt=fmt, producer=producer: encrypted(work, fmt, producer))

    def split(work, fmt, encrypted=False):
        stem = work / ("split." + fmt)
        secret = KEY if encrypted else None
        options = ["--header-encryption"] if encrypted else []
        qing(cli, "create", stem, package, "--format", fmt, "--volume", "65536", *options, work=work, secret=secret)
        parts = sorted(work.glob(stem.name + ".[0-9][0-9][0-9]"))
        require(len(parts) > 1, "Creation did not produce numbered volumes")
        before = fingerprints(parts)
        retry = missing_then_restore(cli, parts, work, secret)
        require(seven_extract(seven, parts[0], work / "reference", secret) == expected, "Independent split extraction differs")
        result = verify_read(cli, parts[0], work, expected, secret)
        require(fingerprints(parts) == before, "Volume changed")
        return {**result, **retry, "volumes_sha256": before}

    for fmt in ("zip", "7z"):
        record("qing-volumes-" + fmt, lambda work, fmt=fmt: split(work, fmt))

    record("qing-encrypted-split-7z", lambda work: split(work, "7z", encrypted=True))

    def later_volume(work, fmt):
        stem = work / ("letters." + fmt)
        qing(cli, "create", stem, package, "--format", fmt, "--volume", "65536", work=work)
        parts = sorted(work.glob(stem.name + ".[0-9][0-9][0-9]"))
        require(len(parts) >= 3, "Expected at least three volumes")
        first, second = parts[:2]
        before = fingerprints(parts)
        saved = work / "saved-first-volume"
        diagnostics = {}
        requirements = []
        for present, hint in ((True, "open the first archive volume"), (False, "missing archive volume")):
            if not present:
                first.rename(saved)
            try:
                for action in ("list", "test", "extract"):
                    dest = [work / "unavailable-output"] if action == "extract" else []
                    error = qing(cli, action, second, *dest, work=work, expect_error=True)
                    diagnostics[f"{action}-first-{'present' if present else 'absent'}"] = error
                    requirements.append(hint in error.lower() and first.name in error)
            finally:
                if not present:
                    saved.rename(first)
        require(not manifest(work / "unavailable-output"), "Opening later volume published unexpected files")
        result = verify_read(cli, first, work, expected)
        require(fingerprints(parts) == before, "Opening a later volume changed the set")
        require(all(requirements), f"Later-volume guidance differs: {diagnostics}")
        return {**result, "later_volume_diagnostics": diagnostics, "volumes_sha256": before}

    for fmt in ("zip", "7z"):
        record("opened-numbered-second-volume-" + fmt, lambda work, fmt=fmt: later_volume(work, fmt))

    def fixed_source(work, originals, pins, secret=None, retry=False, independent_reader=None):
        files = []
        for original in originals:
            require(file_digest(original) == pins[original.name], f"Fixture digest differs: {original}")
            files.append(Path(shutil.copyfile(original, work / original.name)))
        before = fingerprints(files)
        if independent_reader == "tar":
            (work / "reference").mkdir()
            run(tar, "-xf", files[0], "-C", work / "reference", cwd=work)
            reference = manifest(work / "reference")
        else:
            reference = seven_extract(seven, files[0], work / "reference", secret)
        require(any(v is not None for v in reference.values()), "Empty reference manifest")
        retry_evidence = missing_then_restore(cli, files, work, secret) if retry else {}
        if secret:
            retry_evidence["wrong_password_diagnostic"] = qing(cli, "test", files[0], work=work,
                                                                secret="incorrect-fixture", expect_error=True)
        result = verify_read(cli, files[0], work, reference, secret)
        require(fingerprints(files) == before, "Reading or retry changed archive")
        return {**result, **retry_evidence, "volumes_sha256": before,
                "reference": "system libarchive" if independent_reader == "tar" else "external 7-Zip"}

    def bandizip(work, name):
        source = FIXTURES / "original-bandizip"
        archive = work / name
        original = "noise.bin" if name == "split.zip" else "hello.txt"
        ref = {original: file_digest(source / original)}
        members = [source / name]
        if name == "split.zip":
            members += sorted(source.glob("split.z[0-9][0-9]"))
        paths = [Path(shutil.copyfile(p, work / p.name)) for p in members]
        before = fingerprints(paths)
        retry = missing_then_restore(cli, paths, work) if len(paths) > 1 else {}
        result = verify_read(cli, archive, work, ref)
        require(fingerprints(paths) == before, "Bandizip fixture was modified")
        return {**result, **retry, "volumes_sha256": before, "reference": "original Bandizip source files"}

    for name in ("split.zip", "created.zipx", "created.lzh", "libarchive.iso"):
        record("published-fixture-" + name, lambda work, name=name: bandizip(work, name))

    deep = FIXTURES / "deep"
    classic = deep / "rar15"
    old_pins = json.loads((classic / "SOURCE.json").read_text(encoding="utf8"))["sha256"]
    new_pin = json.loads((deep / "SOURCE.json").read_text(encoding="utf8"))["sha256"]
    record("rar-classic", lambda work: fixed_source(work, [classic / "compressed.rar"], old_pins))
    record("rar5", lambda work: fixed_source(work, [deep / "rar5-m3.rar"], {"rar5-m3.rar": new_pin},
                                             independent_reader="tar"))
    names = ["multivol_oldnaming_rar300.rar", "multivol_oldnaming_rar300.r00"]
    record("rar-old-volumes", lambda work: fixed_source(work, [classic / n for n in names], old_pins, retry=True))
    if rar50:
        record("rar5-solid", lambda work: fixed_source(work, [rar50 / "solid.rar"], RARS, independent_reader="tar"))
        record("rar5-encrypted", lambda work: fixed_source(work, [rar50 / "header_encrypted.rar"], RARS,
                                                           secret="password"))
        record("rar5-volumes", lambda work: fixed_source(work, [rar50 / f"multivol.part{i}.rar" for i in (1, 2, 3)],
                                                         RARS, retry=True))
        record("rar5-encrypted-volumes", lambda work: fixed_source(
            work, [rar50 / f"encrypted_multivol.part{i}.rar" for i in (1, 2, 3)], RARS, secret="password", retry=True))
    require(manifest(src) == expected, "An operation modified the original source files")
    return cases


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--sevenzip", type=Path, required=True)
    parser.add_argument("--tar", type=Path, required=True)
    parser.add_argument("--zstd", type=Path, help="Independent zstd CLI if bsdtar lacks a built-in Zstd filter")
    parser.add_argument("--rar50", type=Path)
    parser.add_argument("--receipt", type=Path, required=True)
    args = parser.parse_args()
    cli, seven, tar = (p.resolve(strict=True) for p in (args.cli, args.sevenzip, args.tar))
    zstd = args.zstd.resolve(strict=True) if args.zstd else None
    powershell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    require(seven.parent != cli.parent / "runtime/7zip", "Use an independently installed 7-Zip")
    with tempfile.TemporaryDirectory(prefix="qz-compatibility-") as directory:
        root = Path(directory).resolve()
        for key in ("LOCALAPPDATA", "APPDATA", "TEMP", "TMP"):
            path = root / key
            path.mkdir()
            os.environ[key] = str(path)
        os.environ.pop("OPEN_ARCHIVE_PROFILE", None)
        versions = {
            "python": platform.python_version(),
            "bsdtar": run(tar, "--version", cwd=root).strip(),
            "7zip": run(seven, "i", cwd=root).strip().splitlines()[0],
        }
        if zstd:
            versions["zstd"] = run(zstd, "--version", cwd=root).strip()
        cases = matrix(cli, seven, tar, powershell, zstd, args.rar50, root)
    report = {"platform": platform.platform(), "reference_versions": versions,
              "scenario_count": len(cases), "passed_count": sum(case["passed"] for case in cases),
              "script_sha256": file_digest(Path(__file__)), "binaries": fingerprints([cli, cli.with_name("obz-worker.exe"), cli.with_name("qing_zip_app.dll")]),
              "reference_sha256": fingerprints([seven, seven.with_suffix(".dll"), tar, powershell] + ([zstd] if zstd else [])),
              "supplemental_rars_0_11_0_fixtures": bool(args.rar50),
              "optional_fixture_source": "rars 0.11.0 (Apache-2.0), crates/rars/tests/fixtures/rar50",
              "ordinary_files_only": True, "cases": cases}
    args.receipt.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf8")
    return int(not all(case["passed"] for case in cases))


if __name__ == "__main__":
    raise SystemExit(main())
