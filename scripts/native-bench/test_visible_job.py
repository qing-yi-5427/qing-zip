"""Exercise Windows Job handles and an empty thread. Never start a GUI or a child."""
from __future__ import annotations

from pathlib import Path
import threading
import unittest
from unittest.mock import Mock, patch
import uuid

import pywintypes
import win32api
import win32job
import winerror

import visible_host as host


def flags(job):
    limits = win32job.QueryInformationJobObject(job, win32job.JobObjectExtendedLimitInformation)
    return limits["BasicLimitInformation"]["LimitFlags"]


class WindowsContracts(unittest.TestCase):
    def assert_released(self, name):
        with self.assertRaises(pywintypes.error) as result:
            win32job.OpenJobObject(win32job.JOB_OBJECT_QUERY, False, name).Close()
        self.assertEqual(result.exception.winerror, winerror.ERROR_FILE_NOT_FOUND)

    def test_new_real_job_is_empty_and_terminates_members_on_close(self):
        token = uuid.uuid4()
        with patch.object(host.uuid, "uuid4", return_value=token):
            job = host.new_empty_job()
        try:
            self.assertTrue(flags(job) & win32job.JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)
            app = Mock(job=job)
            self.assertEqual(host.VisibleApp.pids(app), [])
            self.assertEqual(host.VisibleApp.accounting(app)["TotalProcesses"], 0)
        finally:
            job.Close()
        self.assert_released("QzBench" + token.hex + "Job")

    def test_real_job_collision_fails_before_changing_existing_limits(self):
        token = uuid.uuid4()
        name = "QzBench" + token.hex + "Job"
        win32api.SetLastError(0)
        original = win32job.CreateJobObject(None, name)
        try:
            self.assertEqual(win32api.GetLastError(), 0)
            initial = flags(original)
            with patch.object(host.uuid, "uuid4", return_value=token):
                with self.assertRaisesRegex(RuntimeError, "Job name collision"):
                    host.new_empty_job()
            self.assertEqual(flags(original), initial)
        finally:
            original.Close()
        self.assert_released(name)

    def test_startup_info_and_real_job_close_before_launch(self):
        token = uuid.uuid4()
        # Use the actual STARTUPINFO and Job APIs, stop before any session query.
        with (patch.object(host.uuid, "uuid4", return_value=token),
              patch.object(host, "environment", return_value={}),
              patch.object(host, "local_session") as session,
              patch.object(host.win32process, "CreateProcess") as launch,
              patch.dict(host.LEGACY, guard=Mock(side_effect=RuntimeError("Stop here")))):
            with self.assertRaisesRegex(RuntimeError, "Stop here"):
                with host.bounded_window(Path("dummy"), Path("dummy.zip"), Path("profile"), {}, Mock()):
                    self.fail("Unexpected window")
            session.assert_not_called()
            launch.assert_not_called()
        self.assert_released("QzBench" + token.hex + "Job")

    def test_empty_own_thread_can_be_enumerated_without_desktop_access(self):
        result = []

        def check():
            app = Mock(tid=win32api.GetCurrentThreadId())
            result.append(host.VisibleApp.windows(app))

        thread = threading.Thread(target=check)
        thread.start()
        thread.join(timeout=2)
        self.assertEqual(result, [[]])


if __name__ == "__main__":
    unittest.main()
