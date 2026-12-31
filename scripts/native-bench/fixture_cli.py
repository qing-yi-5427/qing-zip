"""Check published qzip.exe using the repository's ordinary interoperability samples.

Windows Actions only. Copy fixtures to a private profile, never launch extracted
files, and retain only hashes, counts and exit codes in the workflow artifact.
"""
import bz2
import gzip
import hashlib
import io
import lzma
import struct
import tarfile
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "qzip-rs/tests/fixtures"
CANDIDATE = ROOT / "dist/candidate"
OUT = ROOT / "evidence/compatibility"
SAMPLES = {
    "generated": "tiny.cab tiny.wim tiny.deb tiny.asar sample.txt.gz joined.txt.gz damaged.txt.gz sample.txt.bz2 sample.txt.xz",
    "original-bandizip": "created.zipx created.lzh libarchive.iso split.zip created.iso",
    "disc": "deflate.daa method1.isz method2.isz method3.isz",
    "envelopes": "payload.txt.lz payload.uue payload.xxe",
    "korean": "store5.egg lzma5.egg solid.egg store_empty.alz bzip2_dlz.alz split_store.vol1.egg split_store.alz",
    "legacy": "license1.ace license2.ace",
    "zpaq": "plain.zpaq",
    "pma": "test_archives_pmarc124_pm0.pma test_archives_pmarc124_pm1.pma test_archives_pmarc2_pm2.pma",
}
PARTS = {
    "split.zip": [f"split.z{i:02d}" for i in range(1, 7)],
    "split_store.vol1.egg": ["split_store.vol2.egg", "split_store.vol3.egg"],
    "split_store.alz": ["split_store.a00", "split_store.a01"],
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def inventory(folder):
    return {p.relative_to(folder).as_posix(): (p.stat().st_size, sha(p))
            for p in folder.rglob("*") if p.is_file()}


def verify_pma(archive, output):
    # Single-member PMarc fixtures have a level-0 header. Each carries its
    # own CRC-16. PM0's CP/M-padded gzip is not the MSX-DOS PM2 text file.
    source = archive.read_bytes()
    data = output.read_bytes()
    end = source[0] + 2
    require(source[20] == 0 and source[2:5] == b"-pm" and end == 24 + source[21],
            "Unexpected PMarc header")
    crc = 0
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = (crc >> 1) ^ (0xA001 if crc & 1 else 0)
    require(crc == int.from_bytes(source[end-2:end], "little"), "PMarc member checksum differs")
    if source[2:7] == b"-pm0-":
        require(source[end:end+len(data)] == data, "Stored bytes including padding changed")
    return f"{crc:04x}"


def generated(path, work, row):
    """Independent writers. No mounting, installing or launching archive members."""
    payload = b"plain qing-zip fixture\n" * 31
    expected = {"sample.txt": payload}
    if path.name in ("joined.txt.gz", "damaged.txt.gz"):
        stream = bytearray(gzip.compress(payload[:64], mtime=0) + gzip.compress(payload[64:], mtime=0))
        if path.name == "damaged.txt.gz":
            stream[-8] ^= 1  # Only the checksum of the last member is invalid.
        path.write_bytes(stream)
        expected = {path.stem: payload}
    elif path.suffix in (".gz", ".bz2", ".xz"):
        writer = {".gz": gzip, ".bz2": bz2, ".xz": lzma}[path.suffix]
        path.write_bytes(writer.compress(payload))
    elif path.suffix in (".cab", ".wim"):
        source = work / "sample.txt"
        source.write_bytes(payload)
        if path.suffix == ".cab":
            tool = Path(os.environ["SystemRoot"]) / "System32/makecab.exe"
            args = [source.name, path.name]
        else:
            tool = Path(os.environ["ProgramFiles"]) / "7-Zip/7z.exe"
            args = ["a", "-twim", path, source.name]
        row["writer"] = [tool.name, sha(tool)]
        subprocess.run([tool, *args], cwd=work, check=True, capture_output=True,
                       stdin=subprocess.DEVNULL, timeout=30, creationflags=subprocess.CREATE_NO_WINDOW)
        if path.suffix == ".cab":
            # makecab takes its output using the system ANSI code page.
            # Put the finished CAB in a Unicode directory only after writing it.
            (work / path.name).rename(path)
        require(source.read_bytes() == payload, "Writer changed input")
    elif path.suffix == ".asar":
        expected["章节/详情.txt"] = b"nested"
        header = {"files": {"sample.txt": {"offset": "0", "size": len(payload)},
                            "章节": {"files": {"详情.txt": {"offset": str(len(payload)), "size": 6}}}}}
        text = json.dumps(header, ensure_ascii=False).encode()
        body = text + bytes(-len(text) % 4)
        path.write_bytes(struct.pack("<4I", 4, len(body)+8, len(body)+4, len(text))
                         + body + payload + b"nested")
    elif path.suffix == ".deb":
        def packed(name, data):
            buf = io.BytesIO()
            with tarfile.open(fileobj=buf, mode="w") as archive:
                member = tarfile.TarInfo(name)
                member.size = len(data)
                archive.addfile(member, io.BytesIO(data))
            return gzip.compress(buf.getvalue(), mtime=0)

        control = b"Package: qing-fixture\nVersion: 1\nArchitecture: all\nDescription: inert text\n"
        expected = {"debian-binary": b"2.0\n", "control.tar.gz": packed("control", control),
                    "data.tar.gz": packed("sample.txt", payload)}
        with path.open("xb") as archive:
            archive.write(b"!<arch>\n")
            for name, data in expected.items():
                fields = f"{name+'/':16}{0:<12}{0:<6}{0:<6}{'100644':8}{len(data):<10}`\n"
                require(len(fields) == 60, "Invalid ar member header")
                archive.write(fields.encode("ascii") + data + b"\n"*(len(data) % 2))
    else:
        raise ValueError("Unknown generated fixture")
    return {k: (len(v), hashlib.sha256(v).hexdigest()) for k, v in expected.items()}


def trial(exe, folder, name, work, row):
    inputs = work / "输入 样本"
    inputs.mkdir()
    archive = inputs / name
    if folder == "generated":
        row["reference"] = generated(archive, work, row)
    else:
        for leaf in [name, *PARTS.get(name, [])]:
            shutil.copyfile(FIXTURES/folder/leaf, inputs/leaf)
    before = inventory(inputs)
    row.update(inputs=before, calls=[])
    env = {**os.environ, **{k: str(work) for k in
                           ("APPDATA", "LOCALAPPDATA", "TEMP", "TMP", "USERPROFILE")}}

    def invoke(action, *args, expected=0):
        proc = subprocess.run([exe, action, archive, *args], cwd=work, env=env,
                              stdin=subprocess.DEVNULL, capture_output=True, timeout=60,
                              creationflags=subprocess.CREATE_NO_WINDOW)
        row["calls"].append([action, proc.returncode])
        require(proc.returncode == expected, f"{action} returned {proc.returncode}: {proc.stderr[:200]!r}")
        if expected:
            require(not proc.stdout and proc.stderr.strip(), "Missing or ambiguous CLI diagnostic")
        else:
            return json.loads(proc.stdout)

    try:
        if name == "damaged.txt.gz":
            invoke("test", expected=1)
            rejected = work / "失败"
            invoke("extract", rejected, expected=1)
            require(not inventory(rejected), "A partial stream escaped on checksum failure")
            row["rejected"] = True
            return
        if name == "created.iso":
            # Known inconsistent image. Do not accept a successful verification.
            invoke("test", expected=1)
            return
        entries = [e for e in invoke("list")["entries"] if not e["is_dir"]]
        listing = {e["name"].replace("\\", "/").removeprefix("./"): e["size"] for e in entries}
        require(len(listing) == len(entries) > 0, "Empty or duplicate listing")
        require(invoke("test")["valid"] is True, "Integrity was not confirmed")
        full = work / "全部"
        invoke("extract", full)
        files = inventory(full)
        row.update(outputs=files, listing=listing)
        if folder == "generated" and archive.suffix == ".gz":
            # The final Gzip trailer gives only its own member size modulo 2^32.
            # Unknown is never a declaration that the decoded output is empty.
            require(len(entries) == 1 and entries[0]["size_known"] is False and
                    listing == {archive.stem: 0}, "Unexpected Gzip size or filename")
            row["unknown_size"] = True
        else:
            require({k: v[0] for k, v in files.items()} == listing, "Size or name mismatch")
        if folder == "generated":
            require(files == row["reference"], "Generated fixture names or bytes differ")
        reference = None
        if folder in ("original-bandizip", "disc"):
            reference = FIXTURES/"original-bandizip"/("noise.bin" if name == "split.zip" else "hello.txt")
        elif folder == "envelopes":
            reference = FIXTURES/"envelopes/payload.expected"
        elif folder == "legacy":
            reference = ROOT/"licenses/rust/unarc-rs-0.8.0/LICENSE"
        if reference:
            expected = row["expected"] = sha(reference)
            require(len(files) == 1 and next(iter(files.values()))[1] == expected,
                    "Unexpected decoded bytes")
        if folder == "zpaq":
            expected = row["expected"] = hashlib.sha256(b"Open Archive ZPAQ fixture\n").hexdigest()
            require(files["hello.txt"][1] == expected, "Different ZPAQ text")
        if folder == "pma":
            require(len(files) == 1, "Unexpected PMarc file count")
            row["member_crc"] = verify_pma(archive, full / next(iter(files)))
        one = work / "单项"
        selected = max(entries, key=lambda e: e["size"])["name"]
        row["selected"] = selected
        key = selected.replace("\\", "/").removeprefix("./")
        invoke("extract", one, "--include", selected)
        require(inventory(one) == {key: files[key]}, "Selection differs from full extraction")
        if name == "payload.txt.lz":
            for action, args in (("list", ["extra"]), ("test", ["extra"]),
                                 ("extract", [one, "extra"]), ("extract", [one])):
                invoke(action, *args, expected=1)
                require(inventory(one) == {key: files[key]}, "Failed command changed existing output")
    finally:
        row["inputs_unchanged"] = inventory(inputs) == before
        require(row["inputs_unchanged"], "Source or sibling volume changed")


def main():
    require(os.name == "nt" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.environ.get("RUNNER_ARCH") == "X64" and os.environ.get("QING_ZIP_ISOLATED") == "1",
            "Expected disposable x64 Windows runner")
    manifest = CANDIDATE/"build.json"
    build = json.loads(manifest.read_bytes())
    package = CANDIDATE/("qing-zip-" + build["version"] + "-portable")
    exe = package/"qzip.exe"
    require({k: v[1] for k, v in inventory(package).items()} == build["files"], "Different portable bytes")
    OUT.mkdir(parents=True)
    report = dict(manifest=sha(manifest), cli=sha(exe), cases={})
    failed = []
    for folder, names in SAMPLES.items():
        for name in names.split():
            row = report["cases"][folder+"/"+name] = {}
            with tempfile.TemporaryDirectory(prefix="qing-interop-") as tmp:
                try:
                    trial(exe, folder, name, Path(tmp), row)
                    row["passed"] = True
                except (OSError, subprocess.SubprocessError, KeyError, ValueError) as error:
                    failed.append(name)
                    row.update(passed=False, error=str(error)[:350])
                    print(name, row["error"], flush=True)
    if not failed:
        cases = report["cases"]
        for group in (("store5.egg", "lzma5.egg", "store_empty.alz"),
                      ("split_store.vol1.egg", "split_store.alz")):
            first, *others = (cases["korean/" + name]["outputs"] for name in group)
            if not all(files == first for files in others):
                failed.append("Different EGG and ALZ outputs " + str(group))
    report.update(complete=not failed, failed=failed)
    (OUT/"fixtures.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf8")
    require(not failed, f"Incomplete compatibility checks: {failed}")


if __name__ == "__main__":
    main()
