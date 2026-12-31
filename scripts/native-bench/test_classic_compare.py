"""Offline checks. No desktop, app, system setting or corpus generation."""
from __future__ import annotations

from collections import Counter
from contextlib import redirect_stdout
from io import StringIO
from datetime import datetime, timedelta, timezone
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from PIL import Image

from classic_compare import audit
from classic_session import samples, session_span
from classic_diagnostics import cli_values, count_overlap, monitor, observations, series
from classic_inputs import (CASES, GUI, check_receipt, destination, gui_controls, primary)
from native_pair import ROLES, save
from host import digest


EPOCH = datetime(2026, 12, 29, 14, 0, tzinfo=timezone.utc)


def at(i):
    return (EPOCH + timedelta(seconds=i)).isoformat()


def display():
    return dict(displays=[dict(Flags=1, hz=160, physical=[3840, 2160], rotation=0, Device="one")])


def raw_startup():
    rows = []
    for i, phase in enumerate(("calibration", "fresh", "warm")):
        for j, role in enumerate(ROLES):
            s = 4 + (i * 2 + j) * 2
            rows.append(dict(case="archive", build=role, phase=phase, rep=int(bool(i)),
                             started_utc=at(s), ended_utc=at(s + 1), tree_cleanup_ms=995,
                             compilers_at_start=[], archive_sha256=GUI["archive"]))
    return dict(started=at(2), trials=rows)


def raw_cli():
    process = dict(processes=1, working_set_bytes=12, private_working_set_bytes=7, private_commit_bytes=4)
    row = dict(exit_code=0, compilers=[], elapsed_ms=31, resume_previous_count=1,
               launch_ms=dict(before_create=.05, created_suspended=.3, job_assigned=.4,
                              before_resume=.55, resume_returned=.64),
               sampled_image_names=["obz.exe"], job_total_processes=1,
               job_peak_private_commit_bytes=20, system_cpu_percent=17, mib_per_second=99,
               samples=[dict(images={"obz.exe": process}, elapsed_ms=1)])
    row.update({"peak_sampled_" + k: v for k, v in process.items() if k != "processes"})
    return row


class InputTests(unittest.TestCase):
    def test_geometry_and_paths(self):
        with self.assertRaises(RuntimeError):
            destination("../test")
        host = display()
        self.assertEqual(primary(host), "one")
        host["displays"][0]["hz"] = 60
        with self.assertRaises(RuntimeError):
            primary(host)

    def test_release_source_and_unchanged_case(self):
        sample = raw_startup()
        builds = {k: dict(signature=k) for k in ROLES}
        sample.update(platform=display(), scripts={"host.py": "a"}, builds=builds,
                      controls=gui_controls("archive"))
        plan = dict(host=dict(platform=display()), packages=dict(builds=dict(gui=builds)),
                    sources=dict(scripts={"host.py": "a"}))
        check_receipt(sample, "archive", plan)
        for replacement in (dict(scripts={}), dict(controls=gui_controls("large")),
                            dict(builds=dict(reversed(builds.items()))), dict(platform={})):
            with self.assertRaises(RuntimeError):
                check_receipt({**sample, **replacement}, "archive", plan)
        sample["trials"][-1]["archive_sha256"] = GUI["quick"]
        with self.assertRaises(RuntimeError):
            check_receipt(sample, "archive", plan)

    def test_unmodified_label_threshold_and_difference_bounds(self):
        reference = Image.new("L", (10, 10), 255)
        actual = reference.copy()
        actual.putpixel((3, 3), 0)
        self.assertTrue(count_overlap(actual, reference)["accepted"])
        actual.putpixel((6, 7), 0)
        result = count_overlap(actual, reference)
        self.assertEqual(result["iou"], .98)
        self.assertFalse(result["accepted"])
        self.assertEqual(result["local_bbox"], [3, 3, 7, 8])
        blank = Image.new("L", (10, 10))
        self.assertFalse(count_overlap(blank, blank)["accepted"])

    def test_first_probe_matches_have_no_previous_sample(self):
        row = dict(hwnd_ms=12, resize_ms=30, observations=[[41, 13, .023]],
                   previous_unmatched_ms=None)
        self.assertIsNone(observations(row)["previous_gap_ms"])
        row["resize_ms"] = 52
        with self.assertRaises(RuntimeError):
            observations(row)


class ProcessTests(unittest.TestCase):
    def test_lock_transition_straddles_observation(self):
        with TemporaryDirectory() as temp:
            path = Path(temp) / "session.txt"
            path.write_text(f"utc action flag\n{at(1)} begin 0\n{at(2)} poll 0\n{at(3)} end 1\n")
            points = samples(path)
            self.assertEqual(session_span(points, EPOCH + timedelta(seconds=1.2),
                                          EPOCH + timedelta(seconds=2.2))["flags"], [0, 1])
            self.assertFalse(session_span(points, EPOCH, EPOCH + timedelta(seconds=1))["covered"])
            path.write_text(f"utc action flag\n{at(1)} begin 0\n{at(2)} poll 0\n")
            with self.assertRaises(ValueError):
                samples(path)

    def test_unobserved_setup_does_not_pass_as_covered(self):
        sample = raw_startup()
        watch = (EPOCH + timedelta(seconds=3), EPOCH + timedelta(seconds=20), [])
        result = monitor(sample, False, watch)
        self.assertTrue(all(v["unaffected"] for v in result["rounds"].values()))
        self.assertFalse(result["fully_watched"])

    def test_calibration_interference_and_bad_trial_order(self):
        sample = raw_startup()
        watch = (EPOCH, EPOCH + timedelta(seconds=20),
                 [(EPOCH + timedelta(seconds=5), EPOCH + timedelta(seconds=6), "cargo", 5)])
        result = monitor(sample, False, watch)
        self.assertFalse(result["rounds"]["archive/0"]["unaffected"])
        self.assertTrue(result["rounds"]["archive/1"]["unaffected"])
        self.assertEqual(result["compiler_pids"], [5])
        sample["trials"][-1]["started_utc"] = at(10)
        with self.assertRaises(RuntimeError):
            monitor(sample, False, watch)

    def test_internal_compilers_preserve_elapsed_but_block_decomposition(self):
        row = raw_cli()
        self.assertEqual(cli_values(row, {"obz.exe"}, "obz.exe")["launch_pre_resume_ms"], .55)
        row["compilers"] = ["cargo"]
        values = cli_values(row, {"obz.exe"}, "obz.exe")
        self.assertNotIn("launch_pre_resume_ms", values)
        self.assertEqual(values["elapsed_ms"], row["elapsed_ms"])

    def test_cli_sampler_must_match_the_bound_generation(self):
        row = raw_cli()
        with self.assertRaisesRegex(RuntimeError, "Unexpected CLI image"):
            cli_values(row, {"obz.exe", "qzip.exe"}, "qzip.exe")
        row["sampled_image_names"] = ["qzip.exe"]
        members = row["samples"][0]["images"]
        members["qzip.exe"] = members.pop("obz.exe")
        self.assertEqual(cli_values(row, {"qzip.exe"}, "qzip.exe")["elapsed_ms"], row["elapsed_ms"])
        with self.assertRaisesRegex(RuntimeError, "Unexpected CLI image"):
            cli_values(row, {"obz.exe", "qzip.exe"}, "obz.exe")

    def test_compiler_warning_cannot_hide_corrupt_clocks(self):
        row = raw_cli()
        row["compilers"].append("cargo")
        row["launch_ms"]["before_resume"] = 60
        with self.assertRaises(RuntimeError):
            cli_values(row, {"obz.exe"}, "obz.exe")

    def test_parallel_process_samples_cannot_exceed_job_size(self):
        row = raw_cli()
        samples = row["samples"][0]["images"]
        samples["worker"] = dict(samples["obz.exe"])
        row["sampled_image_names"].append("worker")
        with self.assertRaisesRegex(RuntimeError, "PID count"):
            cli_values(row, {"obz.exe", "worker"}, "obz.exe")

    def test_process_pool_and_launch_integrity(self):
        for replacement in (dict(peak_sampled_private_commit_bytes=2), dict(resume_previous_count=0),
                            dict(sampled_image_names=["missing.exe"]), dict(elapsed_ms=.1)):
            with self.assertRaises(RuntimeError):
                cli_values({**raw_cli(), **replacement}, {"obz.exe"}, "obz.exe")

    def test_sensitivity_excludes_whole_pair_and_retains_run_order(self):
        def pair(i, roles):
            return [dict(id=i, role=r, values=dict(t=(i if r == "candidate" else 2))) for r in roles]
        groups = {"launch": [pair(1, ROLES), pair(2, ROLES[::-1]), pair(3, ROLES)]}
        review = dict(rounds={i: {"unaffected": i != 2} for i in (1, 2, 3)})
        result = series(groups, review, {3})["launch"]
        values = result["all"]["metrics"]["t"]
        self.assertEqual(values["deltas"], [-1, 0, 1])
        self.assertEqual(values["difference_by_first"]["candidate"]["n"], 1)
        self.assertEqual(result["unaffected_subset"]["rounds"], [1])

    def test_partial_failure_writes_diagnostic_before_strict_rejection(self):
        with TemporaryDirectory() as temp:
            folder = Path(temp)
            plan = dict(host=dict(platform=display()), cases=list(CASES[:2]), prepared_utc=at(0))
            pin = save(folder / "plan.json", plan)
            (folder / "compiler-observations.txt").write_text(
                f"utc action name pid started_utc\n{at(1)} begin\n{at(80)} end\n", encoding="utf8")
            (folder / "session-observations.txt").write_text(
                f"utc action flag\n{at(1)} begin 0\n{at(80)} end 0\n", encoding="ascii")
            args = SimpleNamespace(run="test", plan_sha256=pin, candidate=None, pin=None,
                                   strict=True, recheck=None)
            ok = dict(compiler=dict(ended_utc=at(37)), warnings=Counter(), strict_eligible=True)
            with redirect_stdout(StringIO()), patch("classic_compare.inputs", return_value={}), patch(
                    "classic_compare.audit_case", side_effect=[ValueError("fixture"), ok] * 2):
                with self.assertRaisesRegex(RuntimeError, "Preserve"):
                    audit(args, folder)
                args.recheck = digest(folder / "diagnostics.json")
                args.strict = False
                audit(args, folder)
                args.plan_sha256 = "1" * 64
                with self.assertRaisesRegex(RuntimeError, "Untrusted"):
                    audit(args, folder)


if __name__ == "__main__":
    unittest.main()
