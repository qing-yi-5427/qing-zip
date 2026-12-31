"""In-memory checks only. No application, PDH session, ETW or interactive desktop."""
from __future__ import annotations

from copy import deepcopy
import ctypes
from pathlib import Path
import threading
import unittest
from unittest.mock import Mock, patch

import display_path
import owned_gpu
from passive_scroll import validate_private
from visible_host import MIN_IDLE_MS, QuietSession, VisibleApp, idle_enough, monitor

ENGINE = "luid_0x00000000_0x00112233_phys_0_eng_0_engtype_3D"


class Guard(unittest.TestCase):
    def test_idle_unsigned_wrap_and_ambiguous_times(self):
        self.assertTrue(idle_enough(MIN_IDLE_MS + 4, 4))
        self.assertTrue(idle_enough(MIN_IDLE_MS, 0xfffffff0))
        for now, tick in [(MIN_IDLE_MS, 1), (2**32 - 1, 0), (2, 3), (2**31 + 30, 29)]:
            self.assertFalse(idle_enough(now, tick))

    def test_input_or_foreground_change_aborts_without_reading_window_details(self):
        with patch("visible_host.win32api") as api, patch("visible_host.win32gui") as gui, \
                patch("visible_host.local_session"), patch("visible_host.kernel") as kernel:
            api.GetLastInputInfo.return_value = 11
            gui.GetForegroundWindow.return_value = object()
            kernel.GetTickCount64.return_value = MIN_IDLE_MS+11
            gate = QuietSession()
            api.GetLastInputInfo.return_value -= 1
            with self.assertRaisesRegex(RuntimeError, "Input"):
                gate.check()
            api.GetLastInputInfo.return_value = 11
            gui.GetForegroundWindow.return_value = object()
            with self.assertRaisesRegex(RuntimeError, "Foreground"):
                gate.check()
            self.assertFalse(gui.GetWindowText.called)
            self.assertFalse(gui.EnumWindows.called)

    def test_guard_terminates_only_the_created_job(self):
        app = Mock()
        app.quiet.check.side_effect = RuntimeError("Input activity")
        report = {}
        signalled = threading.Event()
        with patch("visible_host.win32job") as api:
            api.TerminateJobObject.side_effect = lambda *args: signalled.set()
            with self.assertRaisesRegex(RuntimeError, "Input activity"):
                with monitor(app, report):
                    self.assertTrue(signalled.wait(1))
            api.TerminateJobObject.assert_called_once_with(app.job, 1)
        self.assertTrue(report["guard_tripped"])

    def test_existing_gui_is_rejected_before_creating_a_visible_process(self):
        import visible_host
        with (patch.object(visible_host, "win32process") as api,
              patch.object(visible_host, "environment", return_value={}),
              patch.object(visible_host, "win32job") as jobs,
              patch.object(visible_host, "win32api") as last_error,
              patch.dict(visible_host.LEGACY, guard=Mock(side_effect=RuntimeError("Existing GUI"))),
              patch.object(visible_host, "local_session") as session):
            api.STARTUPINFO.return_value.dwFlags = 0
            last_error.GetLastError.return_value = 0
            jobs.QueryInformationJobObject.return_value = {
                "TotalProcesses": 0, "BasicLimitInformation": {"LimitFlags": 0},
            }
            with self.assertRaisesRegex(RuntimeError, "Existing GUI"):
                with visible_host.bounded_window(Path("dummy"), Path("dummy.zip"),
                                                 Path("profile"), {}, Mock()):
                    self.fail("unexpected launch")
            jobs.CreateJobObject.return_value.Close.assert_called_once()
            api.CreateProcess.assert_not_called()
            session.assert_not_called()

    def test_no_pixel_readback_on_visible_host(self):
        with self.assertRaisesRegex(RuntimeError, "Capture is disabled"):
            VisibleApp.capture(None, 1)

    def test_foreign_window_is_rejected_before_content_access(self):
        app = Mock(tid=9, pid=345)
        with patch("visible_host.win32gui") as gui, patch("visible_host.win32process") as ps, \
                patch("visible_host.win32api"):
            gui.EnumThreadWindows.side_effect = lambda tid, visitor, data: visitor(89, data)
            ps.GetWindowThreadProcessId.return_value = (9, 999)
            with self.assertRaisesRegex(RuntimeError, "Unexpected window owner"):
                VisibleApp.windows(app)
            self.assertFalse(gui.GetWindowText.called)
            self.assertFalse(gui.IsWindowVisible.called)

    def test_gui_target_checks_both_ids_for_tuple_and_list(self):
        app = Mock(tid=9, pid=345)
        with (patch("visible_host.win32process") as ps,
              patch("visible_host.check_window") as verify,
              patch("visible_host.dwm") as dwm):
            verify.return_value = {"extended_style": "0x8200180"}
            dwm.DwmGetWindowAttribute.return_value = 0
            for make in (tuple, list):
                for tid, pid in ((9, 345), (8, 345), (9, 346)):
                    verify.reset_mock()
                    ps.GetWindowThreadProcessId.return_value = make((tid, pid))
                    if tid == 9 and pid == 345:
                        VisibleApp.check(app, 12)
                        verify.assert_called_once_with(app, 12)
                    else:
                        with self.assertRaisesRegex(RuntimeError, "Unexpected GUI target"):
                            VisibleApp.check(app, 12)
                        verify.assert_not_called()
            app.alive.return_value = False
            ps.reset_mock()
            with self.assertRaisesRegex(RuntimeError, "exited"):
                VisibleApp.check(app, 12)
            ps.GetWindowThreadProcessId.assert_not_called()

    def test_preflight_bound_to_licensed_binary_data_and_current_protections(self):
        from test_passive_receipts import passive_record
        prior = passive_record()
        current = deepcopy(prior)
        result = prior["observation"]
        self.assertEqual(validate_private(prior, current), result)
        for field, value in [("debug", True), ("mode_name", "visible"), ("complete", False),
                             ("build", "other"), ("scripts", "changed"), ("gpu_reference", "diff")]:
            with self.assertRaises(RuntimeError):
                validate_private({**prior, field: value}, current)
        for field in ["disabled", "noactivate", "inactive", "not_topmost", "visible", "extended_style"]:
            test = deepcopy(prior)
            test["observation"]["ready"][field] = "0x8240180" if field == "extended_style" else False
            with self.assertRaises(RuntimeError):
                validate_private(test, current)
        for field, value in [("confirmed_stopped", False), ("pids", [444, 456]), ("events_lost", 1)]:
            test = deepcopy(prior)
            test["observation"]["trace"][field] = value
            with self.assertRaises(RuntimeError):
                validate_private(test, current)


class Measure(unittest.TestCase):
    def test_target_mode_is_rational_and_requires_active_identity(self):
        self.assertEqual([ctypes.sizeof(t) for t in (
            display_path.PathInfo, display_path.Mode, display_path.Name)], [72, 64, 84])
        target = display_path.PathInfo()
        target.flags = target.target.available = 1
        mode = display_path.Mode()
        mode.kind, mode.signal.scan = 2, 1
        mode.signal.vertical = display_path.Rate(159975, 1000)
        result = display_path.signal_mode(target, [mode], 1)
        self.assertEqual(result["hz"], 159.975)
        self.assertAlmostEqual(result["period_ms"], 6.250976715)
        target.target.id += 1
        with self.assertRaises(RuntimeError):
            display_path.signal_mode(target, [mode], 1)

    def test_gpu_counter_paths_are_exact(self):
        self.assertEqual(owned_gpu.counter_path(123, ENGINE),
                         rf"\GPU Engine(pid_123_{ENGINE})\Utilization Percentage")
        for pid, name in [(0, ENGINE), (-1, ENGINE), ("*", ENGINE), (55, "*"), (12, ENGINE+"#1")]:
            with self.assertRaises(RuntimeError):
                owned_gpu.counter_path(pid, name)

    def test_absent_gpu_counters_never_contribute_zero(self):
        no_data = owned_gpu.summarize({}, [12], [ENGINE])
        self.assertIn("unavailable", no_data)
        self.assertNotIn("max_engine_percent", no_data)
        result = owned_gpu.summarize({(12, ENGINE): 4., (13, ENGINE): 2.},
                                     [12, 13, 14], [ENGINE])
        self.assertEqual(result["max_engine_percent"], 6.)
        self.assertFalse(result["complete_matrix"])
        self.assertEqual(result["matched"][14], 0)
        with self.assertRaisesRegex(RuntimeError, "Unrequested"):
            owned_gpu.summarize({(999, ENGINE): 3.}, [12], [ENGINE])

    def test_no_wildcard_fallback_when_gpu_adapter_changes(self):
        row = {}
        with patch.object(owned_gpu, "win32pdh") as pdh:
            with owned_gpu.counters(Mock(), dict(engines=[ENGINE]), dict(active_luid="0xFFFF"), row):
                pass
            self.assertFalse(pdh.OpenQuery.called)
            self.assertIn("unavailable", row)


if __name__ == "__main__":
    unittest.main()
