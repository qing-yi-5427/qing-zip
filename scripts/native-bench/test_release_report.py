"""Self-contained receipt linkage tests. No archive, GPU or desktop needed."""
from collections import Counter
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import release_report as report

PROGRAM = "3" * 64
SUITE = "workbench_guide"
CASES = ["light", "dark"]
REPLAY = "again/full"
STATS = Counter(launches=2, secondary=0, cases=2, png=2)


def save(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    payload = json.dumps(data).encode("utf-8")
    path.write_bytes(payload)
    return hashlib.sha256(payload).hexdigest()


class Report(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.base = self.root / "original"
        self.plan = dict(gui_sha256=PROGRAM, manifest_sha256="1"*64, commit="2"*40,
                         suites={SUITE: CASES})
        self.data = dict(binary="qing-zip.exe", hash=PROGRAM, cases={
            c: dict(status="passed", runs=[dict(captures=[
                dict(image=c + ".png", sha256="a"*64)
            ])]) for c in CASES
        })
        self.initial = self.base / SUITE / "workbench.json"
        self.completed = self.root / REPLAY / "workbench.json"
        self.pin = save(self.initial, self.data)
        self.summary = dict(plan_sha256=save(self.base / "plan.json", self.plan),
                            failed={}, passed={SUITE: dict(cases=CASES, totals=STATS, receipt_sha256=self.pin)})
        self.sha = save(self.base / "summary.json", self.summary)
        self.audit = self.enterContext(patch.object(
            report, "audit", return_value=(PROGRAM, set(CASES), STATS, self.pin)))
        self.enterContext(patch.object(report, "verify"))
        self.enterContext(patch.object(report, "EVIDENCE", self.root))

    def collect(self, specs=()):
        return report.inventory("original", self.sha, PROGRAM, report.replacements(specs))

    def fail_first(self):
        self.summary["passed"].clear()
        self.summary["failed"] = {SUITE: "observation"}
        self.sha = save(self.base / "summary.json", self.summary)
        self.assertEqual(save(self.completed, self.data), self.pin)
        self.data["cases"]["dark"]["status"] = "failed"
        save(self.initial, self.data)
        return f"{SUITE}={REPLAY}@{self.pin}"

    def test_complete(self):
        value = self.collect()
        self.assertFalse(value["first_failures"])
        self.assertEqual(value["total"], STATS)
        index = report.markdown(value)
        self.assertIn("../original/workbench_guide/dark/dark.png", index)
        self.assertIn("2 / 2", index)
        self.audit.assert_called_once_with(self.root, "original/workbench_guide", pixels=True)

    def test_first_only_separates_failed_suites_from_verified_totals(self):
        spec = self.fail_first()
        value = report.inventory("original", self.sha, PROGRAM, {}, first_only=True)
        self.assertEqual(value["unresolved"][SUITE]["cases"], ["light", "dark"])
        self.assertEqual(value["total"]["cases"], 0)
        self.assertEqual(value["first_failures"], {SUITE: ["dark"]})
        self.assertIn("1 / 2", report.markdown(value))
        self.assertNotIn("again/", report.markdown(value))
        self.audit.assert_not_called()
        with self.assertRaises(ValueError):
            report.inventory("original", self.sha, PROGRAM, report.replacements([spec]), first_only=True)

    def test_explicit_whole_replay_only(self):
        spec = self.fail_first()
        with self.assertRaises(ValueError):
            self.collect()
        value = self.collect([spec])
        self.assertEqual(value["first_failures"], {SUITE: ["dark"]})
        self.assertEqual(value["total"]["cases"], 2)
        index = report.markdown(value)
        for fragment in ["1 / 2", "../again/full/light/light.png", "../again/full/dark/dark.png",
                         "../original/workbench_guide/workbench.json"]:
            self.assertIn(fragment, index)
        self.assertNotIn("../original/workbench_guide/light/light.png", index)

    def test_partial_or_reordered_replay_not_allowed(self):
        self.fail_first()
        for order in [["dark"], ["dark", "light"], ["light", "dark", "other"]]:
            self.data["cases"] = {name: dict(status="passed") for name in order}
            digest = save(self.completed, self.data)
            with self.assertRaisesRegex(ValueError, "cases changed"):
                self.collect([f"{SUITE}={REPLAY}@{digest}"])
        self.audit.assert_not_called()

    def test_pins_and_scope(self):
        with self.assertRaises(ValueError):
            self.collect([f"{SUITE}={REPLAY}@{self.pin}"])
        with self.assertRaises(ValueError):
            report.inventory("original", "f" * 64, PROGRAM, {})
        with self.assertRaises(ValueError):
            report.inventory("original", self.sha, "f" * 64, {})
        self.initial.write_bytes(b"{}")
        with self.assertRaises(ValueError):
            self.collect()
        save(self.base / "plan.json", {**self.plan, "commit": "f" * 40})
        with self.assertRaises(ValueError):
            self.collect()
        self.audit.assert_not_called()

    def test_duplicate_or_disguised_evidence(self):
        spec = self.fail_first()
        for specs in [[spec, spec], [spec, f"extra={REPLAY}@{self.pin}"],
                      [f"{SUITE}=../escape@{self.pin}"], [spec[:-1]]]:
            with self.assertRaises(ValueError):
                self.collect(specs)
        with self.assertRaises(ValueError):
            report.directory("../outside")
        with self.assertRaises(ValueError):
            report.unique([("cases", 1), ("cases", 2)])
        self.audit.assert_not_called()

    def test_count_or_program_mismatch(self):
        for actual in [("f"*64, set(CASES), STATS, self.pin),
                       (PROGRAM, set(CASES), {**STATS, "png": 1}, self.pin),
                       (PROGRAM, {"light"}, STATS, self.pin)]:
            self.audit.return_value = actual
            with self.assertRaises(ValueError):
                self.collect()


if __name__ == "__main__":
    unittest.main()
