"""Offline checks for the supplementary GPU report. No windows or PDH queries."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from review_gpu_window import inspect_interval


class Observations(unittest.TestCase):
    def setUp(self):
        self.samples = [dict(seconds=.1, running=10, percent=50),
                        dict(seconds=.5, running=20, percent=0)]
        self.direct = dict(pid=5, engine="sample", before_seconds=.01, after_seconds=.02,
                           during_seconds=.47, samples=self.samples)
        self.window = dict(stable_processes=True, concurrent_compilers=[], seconds=.47,
                           before=dict(members=[dict(pid=5)]), after=dict(members=[dict(pid=5)]),
                           gpu=dict(counters={"pid_5_sample": 12}))
        self.row = dict(case="large", rep=1, pid=5,
                        interaction_load=self.window, direct_gpu=self.direct)

    def read(self):
        return inspect_interval(self.row, "sample")

    def test_weight_by_actual_interval(self):
        result = self.read()
        self.assertEqual(result["original"], 12)
        self.assertEqual(result["weighted"], 10)
        self.assertAlmostEqual(result["extra_seconds"], .03)
        self.assertEqual(result["highest"], 50)

    def test_keep_backwards_reading(self):
        self.samples[-1]["running"] = 1
        self.assertEqual(self.read()["backwards"], 1)

    def test_counter_jump(self):
        self.samples.insert(1, dict(seconds=.2, running=110, percent=2))
        self.samples[-1].update(running=3110, percent=100)
        result = self.read()
        self.assertAlmostEqual(result["scale"], 500)
        self.assertEqual(len(result["ceiling"]), 1)
        self.assertEqual(result["ceiling"][0]["delta"], 3000)
        self.assertAlmostEqual(result["ceiling"][0]["units_per_second"], 10_000)
        self.assertEqual(result["highest"], 100)

    def test_require_coverage(self):
        for key, value in [("before_seconds", 0), ("pid", 6), ("engine", "other")]:
            original, self.direct[key] = self.direct[key], value
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                self.read()
            self.direct[key] = original

    def test_reject_ambiguous_owner(self):
        self.window["after"]["members"].append(dict(pid=6))
        with self.assertRaises(RuntimeError):
            self.read()

    def test_reject_bad_observation(self):
        for key, value in [("seconds", .1), ("percent", float("nan")), ("running", -1)]:
            original, self.samples[-1][key] = self.samples[-1][key], value
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                self.read()
            self.samples[-1][key] = original


if __name__ == "__main__":
    unittest.main()
