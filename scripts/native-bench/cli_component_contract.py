"""Check the released CLI contract in both staged arrangements."""
from pathlib import Path
import argparse
import hashlib
import subprocess

import cli_variants as builder
import cli_variant_stage as stage
import compare_cli as contract
from host import digest, environment, require


def check(exe, work, reference):
    work.mkdir()
    env = environment(work.parent / (work.name + "-profile"), False, None)
    usage = None
    results = {}
    trials = contract.fixtures(work)

    def inputs():
        return {p.name: [p.stat().st_ino, p.stat().st_mtime_ns, p.stat().st_size, digest(p)]
                for p in work.iterdir()}

    before = inputs()
    require({k: v[-1] for k, v in before.items()} == reference["inputs"], "Fixture differences")
    require(tuple(x[0] for x in trials) == contract.CASES, "Different contract")
    for name, args, raw, expected in trials:
        proc = subprocess.run([exe, *args], cwd=work, env=env, input=raw, timeout=30,
                              creationflags=subprocess.CREATE_NO_WINDOW, capture_output=True)
        require(inputs() == before, "Inputs changed")
        if name == "default":
            usage = proc.stdout.decode("utf-8")
        contract.verify(proc, expected, usage)
        data = dict(exit_code=proc.returncode)
        for stream in ["stdout", "stderr"]:
            raw = getattr(proc, stream)
            data[stream + "_bytes"] = len(raw)
            data[stream + "_sha256"] = hashlib.sha256(raw).hexdigest()
        require(data == reference["cases"][name]["candidate"], "Result changed for " + name)
        results[name] = data
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--pin", required=True)
    parser.add_argument("--out", type=Path, required=True)
    opts = parser.parse_args()
    root = builder.check_root(opts.root)
    require(opts.out.resolve().parent == root.parent and not opts.out.exists(), "Invalid output")
    plan = builder.confirm(root)
    require(digest(opts.reference) == opts.pin, "Wrong reference")
    ref = builder.read(opts.reference)
    require(ref["complete"] and ref["pairs"] == len(contract.CASES) == 18 and
            ref["bindings"]["candidate"] == plan["release"]["sha256"] and
            ref["bindings"]["manifest"] == plan["receipt_sha256"] and
            ref["bindings"]["script"] == digest(Path(contract.__file__)), "Wrong build or driver")
    candidates = [stage.candidate(root, plan, name) for name in ("release", "component")]
    result = dict(complete=False, reference=opts.pin, test=digest(Path(__file__)),
                  variants=[data for _, data in candidates], legs=[])
    try:
        with stage.staged(root, plan, candidates) as (area, expected):
            for leg in (0, 1):
                runs = stage.placements(area, expected, leg)
                row = dict(leg=leg, tested={})
                for role, build in runs.items():
                    tests = check(Path(build["path"]), area / f"trial-{leg}-{role}", ref)
                    row["tested"][role] = dict(image=build["sha256"], tests=tests)
                require(stage.placements(area, expected, leg) == runs, "Modified package")
                result["legs"].append(row)
                if not leg:
                    stage.exchange(area, [v["sha256"] for v in runs.values()], expected)
        require(not area.exists() and builder.confirm(root) == plan and
                digest(opts.reference) == opts.pin, "Cleanup or inputs")
        result["complete"] = True
    finally:
        builder.save(opts.out, result)


if __name__ == "__main__":
    main()
