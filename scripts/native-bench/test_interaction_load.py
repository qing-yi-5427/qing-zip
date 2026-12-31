"""Job and paired-load tests with fake counters. No GPU sampling or GUI launch."""
from contextlib import contextmanager, nullcontext
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

from PIL import Image

from audit_pair import interaction
import benchmark
import metrics
import paired_ui
from scenes import PREPARATION, STEPS


def fake_run(*, churn=False, missing_gpu=False):
    rss = dict(private_bytes=40, private_ws_bytes=20, ws_bytes=35)
    root = dict(pid=44, image="qing-zip.exe", created=9, **rss)
    members = dict(members=[root], member_count=1, **rss)
    initial = dict(ActiveProcesses=1, TotalProcesses=2, TotalKernelTime=20, TotalUserTime=30)
    final = dict(ActiveProcesses=1, TotalProcesses=2+churn, TotalKernelTime=1000020,
                 TotalUserTime=4000030)
    app = Mock(start=1)
    app.accounting.side_effect = [initial, final]
    gpu = ({"unavailable": "no counters"} if missing_gpu else
           dict(seconds=4.01, counters={"pid_44_copy": 12.0, "pid_44_3d": 37.5},
                by_engine={"copy": 12.0, "3d": 37.5}, max_engine_percent=37.5))
    finish = Mock()
    snapshots = [dict(members, elapsed_ms=m) for m in (997, 5002)]
    with (patch.object(metrics, "job_memory", side_effect=snapshots),
          patch.object(metrics, "competing_compilers", return_value=[]),
          patch.object(metrics, "gpu_sample", return_value=nullcontext((gpu, finish))),
          patch.object(metrics.time, "perf_counter", side_effect=[2, 6])):
        with metrics.process_interval(app) as load:
            finish.assert_not_called()
    finish.assert_called_once_with({44})
    steps = {name: dict(sent_ms=750+i*300, observed_ms=12) for i, name in enumerate(STEPS)}
    for name in PREPARATION:
        steps[name].pop("observed_ms")
    return dict(case="large", build="candidate", pid=44, rep=1, exit=0, steps=steps,
                interaction_load=load, lifetime_ms=5500, accounting=final.copy())


class LoadTests(unittest.TestCase):
    def test_raw_counters_and_interval_are_rechecked(self):
        row = fake_run()
        self.assertFalse(interaction(row))
        group = paired_ui.summary([row])["large/candidate"]
        self.assertEqual(group["interaction_core_percent"]["median"], 12.5)
        self.assertEqual(group["interaction_gpu_busiest_engine_percent"]["median"], 37.5)
        row["interaction_load"]["final"]["TotalKernelTime"] -= 1
        with self.assertRaisesRegex(RuntimeError, "CPU counters"):
            interaction(row)
        row = fake_run()
        row["steps"]["extract_menu"]["sent_ms"] = 999
        with self.assertRaisesRegex(RuntimeError, "outside"):
            interaction(row)
        row = fake_run()
        row["steps"]["dark"]["sent_ms"] = 4999
        with self.assertRaisesRegex(RuntimeError, "Incomplete interaction"):
            interaction(row)

    def test_gpu_membership_and_per_engine_totals_are_recomputed(self):
        row = fake_run()
        counters = row["interaction_load"]["gpu"]["counters"]
        counters["pid_99_other"] = 5
        with self.assertRaisesRegex(RuntimeError, "Unexpected GPU"):
            interaction(row)
        del counters["pid_99_other"]
        counters["pid_44_copy"] += 1
        with self.assertRaisesRegex(RuntimeError, "GPU totals"):
            interaction(row)

    def test_transient_child_and_missing_counters_are_not_zero_gpu_use(self):
        for row in (fake_run(churn=True), fake_run(missing_gpu=True)):
            self.assertTrue(interaction(row))
            result = paired_ui.summary([row])["large/candidate"]
            self.assertNotIn("interaction_gpu_busiest_engine_percent", result)
        row = fake_run(churn=True)
        row["interaction_load"]["stable_processes"] = True
        with self.assertRaisesRegex(RuntimeError, "stability"):
            interaction(row)

    def test_idle_aggregates_only_gpu_samples_with_complete_membership(self):
        rows = [fake_run(), fake_run(churn=True), fake_run(missing_gpu=True)]
        for row in rows:
            row.update(phase="warm", idle=row.pop("interaction_load"))
        result = benchmark.summary(rows)["large/warm/candidate"]
        self.assertEqual(result["idle_gpu_busiest_engine_percent"], metrics.distribution([37.5]))
        self.assertEqual(result["idle_core_percent"]["n"], 3)
        self.assertEqual(result["private_ws_bytes"]["n"], 3)

    def test_resource_window_begins_after_sort_and_defers_png_encoding(self):
        events = []
        image = Image.new("RGB", (20, 20), "white")
        app = Mock(start=0)
        app.capture.return_value = image
        row = dict(case="archive", build="candidate", rep=1, steps={}, captures={})
        plan = {name: (name, image) for name in ("initial", *STEPS)}

        @contextmanager
        def interval(_):
            events.append("start")
            yield {}
            events.append("end")

        def dispatch(_, name):
            events.append(name)
            return 1

        def sample(app, hwnd, start, template, step, name, row, out, pending):
            step.update(observed_ms=20)
            paired_ui.capture(out, row, name, image, pending)

        save = image.save

        def encode(*args, **kwargs):
            events.append("encode")
            return save(*args, **kwargs)

        with (tempfile.TemporaryDirectory() as folder, patch.object(image, "save", encode),
              patch.object(paired_ui, "wait_content", return_value=image),
              patch.object(paired_ui, "WindowInput"), patch.object(paired_ui.time, "sleep"),
              patch.object(paired_ui, "signal_crop"), patch.object(paired_ui, "sample", sample),
              patch.object(paired_ui, "dispatch", dispatch),
              patch.object(paired_ui, "process_interval", interval)):
            paired_ui.replay(app, None, plan, row, Path(folder), True, True)
        self.assertEqual(events, [STEPS[0], "start", *STEPS[1:], "end"] + ["encode"] * 15)
        self.assertEqual(set(row["captures"]), {"initial", *STEPS})


if __name__ == "__main__":
    unittest.main()
