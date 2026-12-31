"""Pure CLI crossover checks. Does not run or compile the test application."""
from __future__ import annotations

import copy
from datetime import datetime, timedelta, timezone
from pathlib import Path
import unittest

from cli_cross import CASES, order
from cli_cross_audit import control, paired, verify_trials
from cli_launch import OPERATIONS
from cli_variant_stage import ROLES, SLOTS, validate_layout
from cli_variants import override
from test_cli_launch import measured

BEGIN = datetime(2026, 1, 1, tzinfo=timezone.utc)


def synthetic(mode="probe"):
    # Assign a fixed cost of 20 to the candidate plus 4 to slot B. Swap legs.
    events = iter((BEGIN + timedelta(seconds=i)).isoformat() for i in range(1000))
    cases = CASES if mode == "full" else CASES[:1]
    data = dict(complete=True, mode=mode, names=["base", "unit"], rounds=2, legs=[],
                started=next(events), checked_sha256="checked", reference_sha256="ref",
                platform="pc", candidates=[dict(name=n, image=dict(sha256=n)) for n in ("base", "unit")],
                pinned={"qzip.exe": "release", "qzip-worker.exe": "worker",
                        "qing-zip.exe": "gui", "runtime/engine.dll": "engine",
                        "runtime/zpaq/qzip-zpaq.exe": "zpaq"},
                corpora={case: dict(files=1, bytes=1024, compressed_bytes=112,
                                   archive_sha256="archive") for case in CASES},
                release_sha256="release", source_plan="plan", scripts={}, commit="commit",
                version="package", cli_version="core")
    for direction in (0, 1):
        leg = dict(index=direction, started=next(events), builds={}, trials=[], warmups=[])
        data["legs"].append(leg)
        for i, role in enumerate(ROLES):
            path = Path("cli-variants/cli-cross-abcdef") / SLOTS[i ^ direction] / "qzip.exe"
            image = data["candidates"][i]["image"]["sha256"]
            leg["builds"][role] = dict(path=str(path), sha256=image,
                                        package={**data["pinned"], "qzip.exe": image})
        for case in cases:
            for rep in range(3):
                for role in order(rep or direction):
                    row = dict(case=case, build=role, rep=rep, verified_files=1,
                               started=next(events), archive_sha256="archive")
                    ops = OPERATIONS if mode == "full" and rep else ("test",)
                    if ops == OPERATIONS:
                        row.update(produced_sha256="archive", size=112)
                    for op in ops:
                        i = ROLES.index(role)
                        run = measured(20*i + 4*(i ^ direction))
                        run.update(started_utc=next(events), ended_utc=next(events),
                                   job_peak_private_commit_bytes=4096,
                                   mib_per_second=1024/(1024**2*run["elapsed_ms"]/1000))
                        row[op] = run
                    row["ended"] = next(events)
                    leg["trials" if rep else "warmups"].append(row)
        leg["finished"] = next(events)
    data["finished"] = next(events)
    return data


def offline(data):
    check = copy.deepcopy(data)
    check.update(mode="check", rounds=0)
    for leg in check["legs"]:
        leg.update(warmups=[], trials=[])
    reference = dict(complete=True, corpora=data["corpora"], platform=data["platform"],
                     builds={"candidate": dict(package=data["pinned"])})
    return check, reference


class Crossover(unittest.TestCase):
    def test_controls_and_matched_slot_contrasts(self):
        for mode, expected in (("probe", 1), ("full", 12)):
            data = synthetic(mode)
            control(data, *offline(data), "checked", "ref")
            self.assertFalse(verify_trials(data, (BEGIN, BEGIN+timedelta(hours=1), [])))
            groups = paired(data)
            self.assertEqual(len(groups), expected)
            for sample in groups.values():
                create = sample["create_process"]
                self.assertEqual(create["paired_delta"]["n"], 4)
                self.assertEqual(create["crossed_delta"]["n"], 2)
                self.assertAlmostEqual(create["crossed_delta"]["median"], 20)
                self.assertAlmostEqual(create["slot_contrast"]["median"], 4)
                self.assertAlmostEqual(sample["post_resume"]["paired_delta"]["median"], 0)

    def test_no_relabeling_path_runtime_or_build(self):
        data = synthetic()
        for key in ("qzip-worker.exe", "qzip.exe", "runtime/engine.dll", "qing-zip.exe"):
            changed = copy.deepcopy(data)
            changed["legs"][1]["builds"]["candidate"]["package"][key] = "other"
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                validate_layout(changed)
        data["legs"][1]["builds"] = data["legs"][0]["builds"]
        with self.assertRaises(RuntimeError):
            validate_layout(data)

    def test_failed_stale_or_partial_control(self):
        data = synthetic()
        for patch in (dict(complete=False), dict(error="failed"), dict(rounds=1),
                      dict(source_plan="other"), dict(reference_sha256="other")):
            with self.subTest(patch=patch), self.assertRaises(RuntimeError):
                control({**data, **patch}, *offline(data), "checked", "ref")

    def test_reject_wrong_trials(self):
        for key in ("rep", "archive_sha256", "produced_sha256", "verified_files", "size", "ended"):
            data = synthetic("full")
            data["legs"][0]["trials"][0][key] = BEGIN.isoformat()
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                verify_trials(data, (BEGIN, BEGIN+timedelta(hours=1), []))

    def test_compiler_overlap_or_missing_observer(self):
        data = synthetic()
        end = BEGIN+timedelta(hours=1)
        self.assertTrue(verify_trials(data, (BEGIN, end, [(BEGIN, end, "cargo", 1)])))
        data["legs"][1]["warmups"][0]["test"]["compilers"] = ["rustc.exe"]
        self.assertTrue(verify_trials(data, (BEGIN, end, [])))
        with self.assertRaises(RuntimeError):
            verify_trials(data, (BEGIN+timedelta(seconds=1), end, []))

    def test_worker_count_changes_prevent_pair_acceptance(self):
        data = synthetic("full")
        data["legs"][1]["trials"][1]["create"]["job_total_processes"] = 3
        warnings = verify_trials(data, (BEGIN, BEGIN+timedelta(hours=1), []))
        self.assertEqual(len(warnings), 1)
        self.assertTrue(warnings[0]["different_job_sizes"])

    def test_only_expected_overrides(self):
        import tomllib
        expected = {"unit": {"codegen-units": 1}, "full": {"codegen-units": 1, "lto": "fat"}}
        for n, opt in (("size", "s"), ("tiny", "z")):
            expected[n] = {**expected["full"], "package": {"qzip-rs": {"opt-level": opt}}}
        self.assertEqual(override("base"), "")
        for name, settings in expected.items():
            self.assertEqual(tomllib.loads(override(name)), {"profile": {"release": settings}})


if __name__ == "__main__":
    unittest.main()
