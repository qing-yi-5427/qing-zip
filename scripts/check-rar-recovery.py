"""Exercise the shipped executable with copies of rars' pinned ordinary fixtures."""
import argparse
import hashlib
import json
import subprocess
import tempfile
from pathlib import Path


def run(cli, *args, ok=True):
    p = subprocess.run([cli, *args], capture_output=True, timeout=60)
    err = p.stderr.decode("utf-8", "replace").strip()
    assert (p.returncode == 0) == ok, (args, p.returncode, err, p.stdout[:500])
    return json.loads(p.stdout) if ok else err


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def scan(folder):
    return {str(p.relative_to(folder)): digest(p) for p in folder.rglob("*") if p.is_file()}


def test(cli, fixtures):
    report = []
    for series in ("multivol_rev", "rev_newstyle", "rev_oldstyle"):
        files = sorted(next(fixtures.rglob(f"{series}.part1.rar")).parent.glob(f"{series}.*"))
        expected = {f.name: digest(f) for f in files if f.suffix == ".rar"}
        last = len(expected)
        cases = [([1], ""), ([3], ""), ([last], ""), ([2, 3], ""), ([2, 3, 4], "insufficient"),
                 ([2], "existing"), ([2], "damaged-rev")]
        if series == "multivol_rev":
            cases += [([], "damaged-data"), ([2], "duplicate-row"), ([2], "damaged-header")]
        for missing, condition in cases:
            with tempfile.TemporaryDirectory(prefix="qz-rev-") as tmp:
                root = Path(tmp)
                src, out = root / "原卷", root / "重建"
                src.mkdir()
                for item in files:
                    if any(item.name == f"{series}.part{i}.rar" for i in missing):
                        continue
                    data = bytearray(item.read_bytes())
                    if condition == "damaged-data" and item.name.endswith(".part3.rar"):
                        data[700] ^= 15
                    if condition == "damaged-rev" and item.suffix == ".rev":
                        data[1024] ^= 31
                    if condition == "damaged-header" and item.suffix == ".rev":
                        data[30] ^= 31
                    if condition == "duplicate-row" and item.name.endswith("part2.rev"):
                        data[:] = item.with_name(f"{series}.part1.rev").read_bytes()
                    (src / item.name).write_bytes(data)
                source = sorted(src.glob("*.rar"))[0]
                before = scan(src)
                if condition == "existing":
                    out.mkdir()
                    (out / "untouched").write_bytes(b"original")
                old = scan(root)
                if not condition and (last not in missing or series == "multivol_rev"):
                    for op in ("list", "test", "extract"):
                        err = run(cli, op, source, *([root / "extract"] if op == "extract" else []), ok=False)
                        assert all(f"{series}.part{i}.rar" in err for i in missing), (op, err, missing)
                        assert scan(root) == old
                valid = condition in ("", "damaged-data")
                first = sorted(src.glob("*.rev"))[0] if 1 in missing or len(missing) == 2 else source
                result = run(cli, "repair-rar", first, out, ok=valid)
                assert before == scan(src)
                assert not list(root.glob(".qing-zip-stage-*"))
                if valid:
                    assert scan(out) == expected
                    assert result["verified"] and result["method"] == "REV"
                    assert set(result["restored"]) == {f"{series}.part{i}.rar" for i in (missing or [3])}
                    assert run(cli, "test", result["archive"])["valid"]
                else:
                    assert old == scan(root)
                    assert out.exists() == (condition == "existing")
                # Keep diagnostic text but never include the runner's profile in receipts.
                detail = expected if valid else result.replace(str(root), "<scratch>").replace(root.as_posix(), "<scratch>")
                report.append(dict(series=series, missing=missing, case=condition or "missing",
                                   restored=valid, source_preserved=True, result=detail))
    for name, offset in (("stored_recovery_10.rar", 1024), ("with_recovery_rar300.rar", 1024),
                         ("with_recovery.rar", 100), ("with_recovery.rar", 85)):
        with tempfile.TemporaryDirectory(prefix="qz-rr-") as tmp:
            src, out = Path(tmp) / name, Path(tmp) / "恢复"
            original = next(fixtures.rglob(name)).read_bytes()
            broken = bytearray(original)
            broken[offset] ^= 45
            src.write_bytes(broken)
            run(cli, "test", src, ok=False)
            result = run(cli, "repair-rar", src, out)
            assert result["verified"] and result["method"] == "RR"
            assert (out / name).read_bytes() == original and src.read_bytes() == broken
            report.append(dict(series="RR", source=name, offset=offset, restored=True, source_preserved=True))
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--fixtures", type=Path, required=True, help="rars 0.11.0 tests/fixtures")
    parser.add_argument("--receipt", type=Path, required=True)
    args = parser.parse_args()
    if not __debug__:
        raise RuntimeError("RAR regression checks require assertions")
    binary = digest(args.cli)
    rows = test(args.cli, args.fixtures)
    assert digest(args.cli) == binary, "CLI changed during recovery checks"
    for row in rows:
        row["cli_sha256"] = binary
    args.receipt.write_text(json.dumps(rows, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"RAR recovery: {len(rows)} scenarios passed")
