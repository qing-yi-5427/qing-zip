"""No ETW or Windows applications are started by this test file."""
from __future__ import annotations

from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

import dxgi_trace
from audit_present import validate_trace
from presents import analyze


class TraceGuards(unittest.TestCase):
    def setUp(self):
        # Keep simulated session names out of live trace logs.
        output = patch("builtins.print")
        output.start()
        self.addCleanup(output.stop)

    def test_filter_is_required_and_start_refusal_never_touches_other_sessions(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(dxgi_trace, "advapi") as api:
            app = Mock(profile=Path(folder), pid=107)
            app.pids.return_value = [107]
            api.StartTraceW.return_value = 5
            with patch.object(dxgi_trace, "job_memory", return_value=dict(
                    members=[dict(pid=107, image="qing-zip.exe")])):
                with self.assertRaises(OSError):
                    with dxgi_trace.tracing(app, 1, {}):
                        self.fail("A refused session must never run")
            self.assertFalse(api.EnableTraceEx2.called)
            self.assertFalse(api.ControlTraceW.called)
            for group in ([], [0], list(range(1, 10))):
                with self.assertRaisesRegex(RuntimeError, "PID filter"):
                    dxgi_trace.enable(0, group)
            self.assertFalse(api.EnableTraceEx2.called)

    def test_filter_failure_still_stops_and_verifies_own_logger(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(dxgi_trace, "advapi") as api:
            app = Mock(profile=Path(folder), pid=101)
            app.pids.return_value = [101]
            api.StartTraceW.return_value = 0
            api.EnableTraceEx2.return_value = 87
            api.ControlTraceW.side_effect = [0, dxgi_trace.NOT_FOUND]
            row = {}
            with patch.object(dxgi_trace, "job_memory", return_value=dict(
                    members=[dict(pid=101, image="qing-zip.exe")])):
                with self.assertRaises(OSError):
                    with dxgi_trace.tracing(app, 1, row):
                        self.fail("The workload must not run without both filters")
            self.assertTrue(row["confirmed_stopped"])
            self.assertEqual([c.args[3] for c in api.ControlTraceW.call_args_list], [1, 0])

    def test_decode_rejects_foreign_pid_before_payload(self):
        xml = """<Event xmlns="http://schemas.microsoft.com/win/2004/08/events/event">
        <System><Provider Guid="{ca11c036-0102-4a2d-a6ad-f03cfed5d3c9}"/>
        <Execution ProcessID="123" ThreadID="456"/><EventID>42</EventID>
        <TimeCreated SystemTime="1970-01-01T00:00:01.2345000Z"/></System>
        <EventData><Data Name="pIDXGISwapChain">0x23</Data></EventData></Event>"""
        with self.assertRaisesRegex(RuntimeError, "Unrequested"):
            dxgi_trace.decode(xml, [124])
        self.assertEqual(dxgi_trace.decode(xml, [123]),
                         (12345000, 123, 456, 42, {"pIDXGISwapChain": 35}))

    def test_group_by_swap_chain_exclude_test_and_status(self):
        records = []
        for when, chain, test, result in [
                (0, 1, 0, 0), (2, 2, 0, 0), (3, 1, 1, 0),
                (4, 1, 0, 1), (7, 1, 0, 0), (8, 2, 0, 0), (58, 1, 0, 0)]:
            fields = dict(pIDXGISwapChain=chain, Flags=test, SyncInterval=0)
            records.append((when*10000, 123, 456, 42, fields))
            records.append((when*10000+200, 123, 456, 43, dict(Result=result)))
        proof = analyze(records, 0, 600000, 160)
        self.assertEqual(proof["counts"]["test_present"], 1)
        self.assertEqual(proof["counts"]["status_0x1"], 1)
        a, b = proof["streams"]
        self.assertEqual(a["intervals_ms"], [7, 51])
        self.assertEqual(b["intervals_ms"], [6])
        self.assertEqual(a["over_two_display_periods"], 1)
        self.assertEqual(a["over_50ms"], 1)
        self.assertEqual(a["call_ms"]["median"], .02)
        with self.assertRaisesRegex(RuntimeError, "Unterminated"):
            analyze(records[:-1], 0, 600000, 160)

    def test_occluded_status_never_counts_as_success(self):
        start = dict(pIDXGISwapChain=12, Flags=0, SyncInterval=0)
        events = [(10, 1, 1, 42, start), (11, 1, 1, 43, dict(Result=0x087a0001)),
                  (20, 1, 1, 42, start), (21, 1, 1, 43, dict(Result=0))]
        rows = analyze(events, 0, 30, 160)["streams"]
        self.assertEqual([s["result"] for s in rows], ["occluded", "success"])
        self.assertTrue(all(len(s["samples"]) == 1 and s["statistics"] is None for s in rows))


class ArchivedTraces(unittest.TestCase):
    @staticmethod
    def receipt(status=0x087a0001):
        records = []
        for i in range(10):
            fields = dict(pIDXGISwapChain=11, Flags=0, SyncInterval=1)
            records.append((i*60000, 77, 33, 42, fields))
            records.append((i*60000+100, 77, 33, 43, dict(Result=status)))
        trace = dict(name="QingBenchDXGI-" + "a"*32, pids=[77], images={"77": "qing-zip.exe"},
                     provider="ca11c036-0102-4a2d-a6ad-f03cfed5d3c9", stop_status=0,
                     events_lost=0, buffers_lost=0, query_after_stop=4201, confirmed_stopped=True)
        return dict(pid=77, trace=trace, desktop="QzBench" + "b"*32, exit=0, children_after_grace=[],
                    wheel_ms=[0], wheel_interval_ms=None, successful_stream=status == 0,
                    **analyze(records, 0, 600000, 160))

    def test_diagnostic_acceptance_is_independent_of_sample_count(self):
        self.assertTrue(validate_trace(self.receipt(0), 160, 1, set()))
        row = self.receipt()
        self.assertFalse(validate_trace(row, 160, 1, set()))
        row["successful_stream"] = True
        with self.assertRaisesRegex(RuntimeError, "acceptance"):
            validate_trace(row, 160, 1, set())

    def test_requires_closed_unique_lossless_session(self):
        seen = set()
        validate_trace(self.receipt(), 160, 1, seen)
        with self.assertRaisesRegex(RuntimeError, "temporary trace"):
            validate_trace(self.receipt(), 160, 1, seen)
        for key in ("events_lost", "buffers_lost", "query_after_stop", "stop_status"):
            row = self.receipt()
            row["trace"][key] = 1
            with self.assertRaisesRegex(RuntimeError, "temporary trace"):
                validate_trace(row, 160, 1, set())

    def test_rejects_missing_api_samples_and_changed_intervals(self):
        row = self.receipt()
        row["counts"]["event_43"] += 1
        with self.assertRaisesRegex(RuntimeError, "Missing API samples"):
            validate_trace(row, 160, 1, set())
        row = self.receipt()
        row["streams"][0]["intervals_ms"][0] += .1
        with self.assertRaisesRegex(RuntimeError, "Changed Present statistics"):
            validate_trace(row, 160, 1, set())

    def test_rejects_stream_with_foreign_pid(self):
        row = self.receipt()
        row["streams"][0]["pid"] = 78
        with self.assertRaisesRegex(RuntimeError, "Unknown PID"):
            validate_trace(row, 160, 1, set())


if __name__ == "__main__":
    unittest.main()
