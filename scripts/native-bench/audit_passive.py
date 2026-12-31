"""Review a passive Release preflight or its visible follow-up entirely offline.

Does not access session state, launch the candidate, take pictures, or start traces.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

from host import require
from passive_checks import validate_visible
from passive_scroll import BANNED_DLLS, ROOT, build, require_current


def load(path):
    path = path.resolve(strict=True)
    require(path.is_relative_to(ROOT / "evidence") and path.name == "passive.json",
            "Expected a local passive receipt")
    raw = path.read_bytes()
    return json.loads(raw), hashlib.sha256(raw).hexdigest()


def summary(row, checksum):
    gpu = row["gpu"]
    require(not BANNED_DLLS.intersection(n.lower() for n in row["loaded"]["os"]),
            "Legacy module in Release")
    return dict(sha256=checksum, active_hz=row["mode"]["hz"], first_after=row["first_after"],
                active_adapter_counters=gpu["active_adapter_observed"],
                observed_gpu_counters=gpu["observed"], queried_gpu_counters=gpu["queried"],
                streams=[dict(event=s["event"], result=s["result"], samples=len(s["samples"]))
                         for s in row["streams"]],
                accepted=row["accepted"], stopped=row["trace"]["confirmed_stopped"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--gpu-reference", type=Path, required=True)
    parser.add_argument("--private", type=Path, required=True)
    parser.add_argument("--visible", type=Path)
    args = parser.parse_args()
    prior, private_hash = load(args.private)
    manifest = build(args.candidate, debug=False)
    preflight = require_current(prior, manifest, args.gpu_reference)
    result = dict(build_json_sha256=manifest["build_json_sha256"],
                  private=summary(preflight, private_hash),
                  scope="DXGI calls only. No physical display or DWM frame timing.")
    if args.visible:
        visible, visible_hash = load(args.visible)
        result["visible"] = summary(validate_visible(prior, private_hash, visible), visible_hash)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
