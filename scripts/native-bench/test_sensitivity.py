"""Synthetic timelines only. Never spawn or inspect other processes."""
from datetime import datetime, timezone
from pathlib import Path
import tempfile
import unittest

from sensitivity import assess, compiler_windows, impact, instant, round_members, span


class Interference(unittest.TestCase):
    def stamp(self, second):
        return f"2026-12-29T11:00:{second:02d}.0000000Z"

    def run_at(self, begin, end):
        return dict(started_utc=self.stamp(begin), ended_utc=self.stamp(end))

    def watch(self, contents):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "log"
            path.write_text("utc action name pid started_utc\n" +
                            "\n".join(f"{self.stamp(t)} {line}" for t, line in contents),
                            encoding="utf-8-sig")
            return compiler_windows(path)

    def test_open_log_and_out_of_order_samples_are_rejected(self):
        with self.assertRaisesRegex(RuntimeError, "incomplete"):
            self.watch([(0, "begin")])
        with self.assertRaisesRegex(RuntimeError, "backwards"):
            self.watch([(10, "begin"), (1, "end")])

    def test_poll_conservatively_includes_creation_to_first_absence(self):
        body = f"cargo 2 {self.stamp(2)}"
        watch = self.watch([(0, "begin"), (3, "observed " + body),
                            (5, "no-longer-visible " + body), (8, "end")])
        self.assertEqual(impact("gui", [self.run_at(1, 2)], watch)["compiler_pids"], [2])
        self.assertEqual(impact("gui", [self.run_at(5, 6)], watch)["compiler_pids"], [2])
        late = impact("gui", [self.run_at(7, 9)], watch)
        self.assertFalse(late["fully_watched"])
        self.assertFalse(late["compiler_pids"])

    def test_complete_pair_is_excluded_even_on_one_hit_or_between_processes(self):
        watch = self.watch([(0, "begin"), (6, "observed rustc 3 " + self.stamp(6)), (10, "end")])
        member = dict(rep=1, build="baseline", case="quick", exit=0,
                      all_paths_observed_ms=30, **self.run_at(1, 2))
        rows = [{**member, "build": role, "phase": phase}
                for role in ("baseline", "candidate") for phase in ("fresh", "warm")]
        self.assertEqual(len(assess("gui", rows, watch)["subset"]), 4)
        rows[1]["compilers_at_start"] = ["link.exe"]
        self.assertEqual(assess("gui", rows, watch)["subset"], {})
        del rows[1]["compilers_at_start"]
        rows[3].update(self.run_at(7, 8))
        self.assertEqual(assess("gui", rows, watch)["subset"], {})
        with self.assertRaisesRegex(RuntimeError, "intact"):
            round_members("gui", rows[1:])

    def test_job_root_filetime_and_missing_coverage(self):
        field = dict(pid=4, created=116444736000000000)
        row = dict(pid=4, idle={"after": {"members": [field]}}, tree_cleanup_ms=15)
        self.assertEqual(span(row)[0], datetime(1970, 1, 1, tzinfo=timezone.utc))
        self.assertEqual(span(row)[1].microsecond, 15000)
        self.assertIsNone(span({}))
        with self.assertRaisesRegex(RuntimeError, "UTC"):
            instant("2026-01-01T00:00:00")

    def test_post_sort_counters_can_record_compilers_between_polls(self):
        watch = self.watch([(0, "begin"), (15, "end")])
        rows = [dict(self.run_at(1, 3), build=role, case="large", rep=1)
                for role in ("baseline", "candidate")]
        rows[0]["interaction_load"] = {"concurrent_compilers": ["rustc.exe"]}
        result = assess("paired", rows, watch)
        self.assertFalse(result["subset"])
        self.assertEqual(result["rounds"]["large"]["1"]["compiler_names"], ["rustc.exe"])

    def test_cli_uses_each_probed_command(self):
        watch = self.watch([(0, "begin"), (15, "end")])
        trial = {name: self.run_at(1, 3) for name in ("create", "test", "extract")}
        trial["test"]["compilers"] = ["rustc.exe"]
        findings = impact("cli", [trial], watch)
        self.assertEqual(findings["compiler_names"], ["rustc.exe"])
        self.assertTrue(findings["fully_watched"])


if __name__ == "__main__":
    unittest.main()
