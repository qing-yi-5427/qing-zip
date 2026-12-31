"""Pure tests for stage aggregation. No applications or external files."""
import unittest

from peak_stages import CLIENT, MODES, STAGES, check_row, plan, summarize


def sample(rep, mode, version):
    initial = dict(client=[0, 0, 1680, 1170], dpi=144, monitor="test", hz=160)
    window = initial if mode in ("default", "capture") else dict(client=[0, 0, *CLIENT])
    return dict(version=version, mode=mode, round=rep, pid=5, exit=0, children_after_grace=[],
                webview_instrumented=False, accounting={"TotalProcesses": 1},
                window=window, initial=initial, lifetime_ms=500,
                memory=dict(member_count=1, members=[{"pid": 5}], private_bytes=120),
                marks={k: dict(ms=i, peak=100 + i) for i, k in enumerate(STAGES)},
                peak_job_commit=150)


class Peaks(unittest.TestCase):
    def test_interleaved_rounds(self):
        sequence = list(plan(["a", "b"], 5))
        self.assertEqual(len(sequence), 50)
        for mode in MODES:
            by_mode = [key for _, m, key in sequence if m == mode]
            for i in range(0, len(by_mode)-2, 2):
                self.assertEqual(by_mode[i:i+2], by_mode[i+2:i+4][::-1])

    def test_summary_requires_full_coverage(self):
        rows = [sample(*args) for args in plan(["a", "b"], 2)]
        report = dict(builds={"a": {}, "b": {}}, rounds=2, trials=rows)
        summary = summarize(report)
        self.assertEqual(summary["a/capture"]["exited"]["n"], 2)
        rows.pop()
        with self.assertRaisesRegex(RuntimeError, "Incomplete"):
            summarize(report)

    def test_peaks_are_monotonic_and_resizes_verified(self):
        record = sample(1, "resize", "a")
        record["marks"]["hwnd"]["peak"] = 0
        with self.assertRaisesRegex(RuntimeError, "monotonic"):
            check_row(record)
        record = sample(1, "resize", "a")
        record["window"] = record["initial"]
        with self.assertRaisesRegex(RuntimeError, "geometry"):
            check_row(record)


if __name__ == "__main__":
    unittest.main()
