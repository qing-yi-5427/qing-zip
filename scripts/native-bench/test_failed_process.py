"""No actual process, window or OS teardown calls in these race tests."""
import unittest
from unittest.mock import patch

import pywintypes
import win32event

import host


class Teardown(unittest.TestCase):
    def exercise(self, waits, error=None):
        record = {}
        process = object()
        with (patch.object(host.win32event, "WaitForSingleObject", side_effect=waits),
              patch.object(host.win32process, "TerminateProcess", side_effect=error) as stop,
              patch.object(host.win32process, "GetExitCodeProcess", return_value=101)):
            host.failed_process(process, record)
        if record.get("forced_cleanup"):
            stop.assert_called_once_with(process, 1)
        else:
            stop.assert_not_called()
        self.assertNotIn("exit", record)
        return record

    def test_already_exiting(self):
        self.assertEqual(self.exercise([win32event.WAIT_OBJECT_0]), {"exit_before_cleanup": 101})

    def test_stop_owned_process(self):
        self.assertEqual(self.exercise([win32event.WAIT_TIMEOUT, win32event.WAIT_OBJECT_0]),
                         {"forced_cleanup": True})

    def test_race_preserves_original_nonzero_exit(self):
        error = pywintypes.error(5, "TerminateProcess", "test")
        result = self.exercise([win32event.WAIT_TIMEOUT, win32event.WAIT_OBJECT_0], error)
        self.assertEqual(result, {"forced_cleanup": True, "exit_during_cleanup": 101})

    def test_refused_and_still_running_is_an_error(self):
        with self.assertRaises(pywintypes.error):
            self.exercise([win32event.WAIT_TIMEOUT] * 2, pywintypes.error(5, "stop", "test"))

    def test_other_errors_are_not_swallowed(self):
        with self.assertRaises(pywintypes.error):
            self.exercise([win32event.WAIT_TIMEOUT], pywintypes.error(6, "stop", "test"))


if __name__ == "__main__":
    unittest.main()
