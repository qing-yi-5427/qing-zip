"""Pure arithmetic and input validation for launch timing. No binaries run."""
from __future__ import annotations

import unittest

from cli_launch import CASES, OPERATIONS, ROLES, paired_summary, phases


def measured(delay):
    return dict(resume_previous_count=1, exit_code=0, job_total_processes=1, compilers=[],
                samples=[dict(elapsed_ms=8 + delay)], elapsed_ms=20 + delay,
                launch_ms=dict(before_create=0.01, created_suspended=5 + delay,
                               job_assigned=6 + delay, before_resume=7 + delay,
                               resume_returned=7.1 + delay))


def example():
    data = dict(rounds=2, trials=[], corpora={})
    for case in CASES:
        data["corpora"][case] = dict(archive_sha256=case, files=2)
        for rep in (1, 2):
            for key in ROLES[::-1] if rep == 1 else ROLES:
                data["trials"].append(dict(
                    case=case, build=key, rep=rep, archive_sha256=case, verified_files=2,
                    **{operation: measured(20 if key == "candidate" else 0)
                       for operation in OPERATIONS}))
    return data


class LaunchTiming(unittest.TestCase):
    def test_old_and_new_are_paired_regardless_of_launch_order(self):
        result = paired_summary(example())
        self.assertEqual(result["all"]["elapsed"]["paired_delta"]["n"], 12)
        self.assertEqual(result["test"]["create_process"]["paired_delta"]["median"], 20)
        self.assertEqual(result["extract"]["post_resume"]["paired_delta"]["median"], 0)
        self.assertEqual(result["small.zip/create"]["resume_call"]["baseline"]["p99"], .1)

    def test_first_sample_is_not_an_execution_boundary(self):
        row = measured(0)
        row["samples"][0]["elapsed_ms"] = 6.5
        self.assertEqual(phases(row)["pre_resume"], 7)
        self.assertEqual(phases(row)["post_resume"], 12.9)

    def test_invalid_boundaries_and_contamination_abort_comparison(self):
        for override in (dict(resume_previous_count=0), dict(job_total_processes=0),
                         dict(exit_code=1), dict(compilers=["cargo.exe"]),
                         dict(elapsed_ms=float("nan")), dict(elapsed_ms=6.9)):
            with self.subTest(override=override), self.assertRaises(RuntimeError):
                phases({**measured(0), **override})

    def test_reordered_missing_duplicate_and_unverified_rows_are_rejected(self):
        for change in ("reverse", "drop", "duplicate", "file_count", "archive"):
            data = example()
            rows = data["trials"]
            if change == "reverse":
                rows.reverse()
            elif change == "drop":
                rows.pop()
            elif change == "duplicate":
                rows.append(rows[-1])
            elif change == "file_count":
                rows[1]["verified_files"] = 1
            elif change == "archive":
                rows[2]["archive_sha256"] = "wrong"
            with self.subTest(change=change), self.assertRaises(RuntimeError):
                paired_summary(data)


if __name__ == "__main__":
    unittest.main()
