"""Paired ordinary ZIP creation measurements on a single pinned portable CLI."""
import argparse
import itertools
import json
import os
from pathlib import Path
import random
import tempfile

from host import digest, environment, require, temporary_data
from metrics import platform_info
from throughput import check_tree, check_zip, cli_binding, create, invoke, reference


def corpus(root, group):
    if group == "direct":
        return reference("single", root)
    if group in ("small", "mixed", "single"):
        return reference(group, root)
    # A large payload with a few sidecars has very little independent
    # Deflate work. Compare against balanced batches with similar file counts.
    if group in ("empty_sidecars", "tiny_sidecars", "large_first", "large_last", "two_large",
                 "at_ratio", "below_ratio", "above_budget"):
        rng = random.Random(1456)
        sizes = {
            "empty_sidecars": [8 * 1024**2] + [0] * 8,
            "tiny_sidecars": [8 * 1024**2] + [4096] * 8,
            "large_first": [8 * 1024**2] + [16384] * 16,
            "large_last": [16384] * 16 + [8 * 1024**2],
            "two_large": [4 * 1024**2, 4 * 1024**2],
            "at_ratio": [1024**2, 32768],
            "below_ratio": [1024**2 - 1, 32768],
            "above_budget": [9 * 1024**2, 262145],
        }[group]
        (root / "payload").mkdir(parents=True)
        result = {}
        for i, size in enumerate(sizes):
            path = root / "payload" / f"sample-{i:02}.bin"
            path.write_bytes(rng.randbytes(size))
            result[path.relative_to(root).as_posix()] = [size, digest(path)]
        return result
    count, size = {"one": (1, 4096), "few": (4, 4096), "random2": (16, 128 * 1024),
                   "blocks": (8, 1024 * 1024), "direct4k": (1, 4096),
                   "128k": (4, 32768), "256k": (8, 32768), "512k": (16, 32768),
                   "1m": (16, 65536), "many": (128, 512)}[group]
    expected = {}
    rng = random.Random(812)
    (root / "payload").mkdir(parents=True)
    for i in range(count):
        path = root / "payload" / f"sample-{i}.bin"
        path.write_bytes(rng.randbytes(size))
        expected[path.relative_to(root).as_posix()] = [size, digest(path)]
    return expected


def measure(cli, out):
    out.mkdir(parents=True, exist_ok=False)
    binding = cli_binding(cli, "candidate")
    rows = []
    result = dict(complete=False, binding=binding, platform=platform_info(), rows=rows,
                  driver=digest(Path(__file__)), scope="Level 5 ZIP. No cache flush. Whole CLI job.")
    with temporary_data() as root:
        env = environment(root / "profile", False, None)
        for case in ("direct4k", "one", "few", "many", "128k", "256k", "512k", "1m",
                     "random2", "small", "blocks", "single", "direct", "mixed",
                     "empty_sidecars", "tiny_sidecars", "large_first", "large_last", "two_large",
                     "at_ratio", "below_ratio", "above_budget"):
            source = root / case
            expected = corpus(source, case)
            size = sum(v[0] for v in expected.values())
            input_path, members = source / "payload", expected
            if case in ("direct4k", "direct"):
                [(name, metadata)] = expected.items()
                input_path = source / name
                members = {input_path.name: metadata}
            for path in [*source.rglob("*"), source]:
                os.utime(path, (1755473400, 1755473400))
            check_tree(source, expected)
            # Rotate all six orders. Verify the complete member set outside the timer.
            for n, order in enumerate(itertools.permutations(("auto", "1", "2")), 1):
                for threads in order:
                    with tempfile.TemporaryDirectory(dir=root) as work:
                        archive = Path(work) / "test.zip"
                        args = create(archive, input_path)
                        if threads != "auto":
                            args += ["--threads", threads]
                        sample = invoke(cli, args, Path(work), env, size)
                        check_zip(archive, members)
                        rows.append(dict(case=case, rep=n, threads=threads, files=len(expected),
                                         size=size, compressed=archive.stat().st_size,
                                         archive_sha256=digest(archive), measurement=sample))
            check_tree(source, expected)
            case_rows = [row for row in rows if row["case"] == case]
            require(len(case_rows) == 18 and len({row["archive_sha256"] for row in case_rows}) == 1,
                    "Different ZIP bytes across thread choices")
            print(case, len(expected), size, flush=True)
    require(cli_binding(cli, "candidate") == binding, "Portable changed")
    result["complete"] = True
    (out / "threads.json").write_text(json.dumps(result), encoding="utf8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    options = parser.parse_args()
    measure(options.candidate.resolve(strict=True), options.out)
