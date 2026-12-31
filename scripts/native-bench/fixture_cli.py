"""Check published qzip.exe using the repository's ordinary interoperability samples.

Windows Actions only. Copy fixtures to a private profile, never launch extracted
files, and retain only hashes, counts and exit codes in the workflow artifact.
"""
import hashlib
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


def trial(exe, folder, name, work, row):
    inputs = work / "输入 样本"
    inputs.mkdir()
    for leaf in [name, *PARTS.get(name, [])]:
        shutil.copyfile(FIXTURES/folder/leaf, inputs/leaf)
    archive = inputs / name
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
        require({k: v[0] for k, v in files.items()} == listing, "Size or name mismatch")
        row.update(outputs=files)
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
                except (OSError, subprocess.TimeoutExpired, KeyError, ValueError) as error:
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
