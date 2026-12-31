"""Timing summaries must retain outliers, paired ordering and either-side interference."""
import unittest

from launch_pairs import PHASES, OBSERVED, summarize


def observation(ms):
    return {**dict.fromkeys(OBSERVED, ms), "stage_ms": dict.fromkeys(PHASES, ms/10)}


def trial(first, second, busy=False, state="fresh"):
    return {"case": "archive", "state": state, "control": observation(first),
            "change": observation(second), "observed_compilers": ["rustc.exe"] if busy else []}


class SummaryTests(unittest.TestCase):
    def test_paired_delta_not_difference_of_aggregate_medians(self):
        rows = [trial(500, 400), trial(300, 290), trial(405, 530)]
        data = summarize(rows)["archive-fresh"]["all"]
        for key in OBSERVED:
            self.assertEqual(data[key]["control"]["median"], 405)
            self.assertEqual(data[key]["change"]["median"], 400)
            self.assertEqual(data[key]["paired_delta"]["median"], -10)
            self.assertEqual(data[key]["paired_delta"]["p99"], 125)
            self.assertEqual(data[key]["lower"], 2)
        for key in PHASES:
            self.assertEqual(data[key]["paired_delta"]["median"], -1)

    def test_quiet_results_exclude_whole_pair_and_do_not_mix_profiles(self):
        data = summarize([trial(1,2), trial(8,4,True), trial(16,6,True,"reused")])
        fresh = data["archive-fresh"]
        self.assertEqual(fresh["all"]["uia_observed_ms"]["control"]["n"], 2)
        self.assertEqual(fresh["quiet"]["uia_observed_ms"]["paired_delta"]["median"], 1)
        self.assertIsNone(data["archive-reused"]["quiet"]["gpui_platform"]["control"])
        self.assertEqual(data["archive-reused"]["all"]["gpui_platform"]["lower"], 1)


if __name__ == "__main__":
    unittest.main()
