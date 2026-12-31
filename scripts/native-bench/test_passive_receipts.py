"""Synthesize private and visible receipts without opening a window or tracing."""
from copy import deepcopy
import unittest
from unittest.mock import patch
from pathlib import Path
import json

from metrics import distribution
from passive_checks import validate_private, validate_visible
from passive_scroll import reviewed_gpu
from presents import analyze
from visible_host import MIN_IDLE_MS

ENGINE = "luid_0x00000000_0x00112233_phys_0_eng_0_engtype_3D"
CHECKSUM = "b" * 64


def passive_record(visible=False, *, success=None):
    if success is None:
        success = visible
    item = dict(extended_style="0x8200180", disabled=True, noactivate=True,
                not_topmost=True, inactive=True, visible=True)
    trace = dict(confirmed_stopped=True, pids=[456], events_lost=0, buffers_lost=0,
                 job_total_before=2, job_total_after=2, buffers=1, name="QingBenchDXGI-" + ("1" if visible else "2") * 32,
                 images={"456": "qing-zip.exe"}, provider="ca11c036-0102-4a2d-a6ad-f03cfed5d3c9",
                 stop_status=0, query_after_stop=4201)
    events = []
    for i in range(12):
        t = i * 100000
        events += [(t, 456, 123, 42, dict(Flags=0, pIDXGISwapChain=1, SyncInterval=0)),
                   (t+200, 456, 123, 43, dict(Result=0 if success else 0x087a0001))]
    mode = dict(hz=100., signal_hz=[100000, 1000], period_ms=10.,
                signal_pixels=[3840, 2160], active_luid="0x00000000_0x00112233")
    gpu = dict(queried=1, observed=1, per_pid={"456": {ENGINE: 2.25}}, matched={"456": 1},
               by_engine={ENGINE: 2.25}, max_engine_percent=2.25, complete_matrix=True,
               seconds=1.5, active_adapter_paths=1, active_adapter_observed=1)
    result = dict(before=item, ready=item.copy(), after=item.copy(), exit=0, first_after=252,
                  children_after_grace=[], pid=456, trace=trace, mode=mode, gpu=gpu,
                  loaded=dict(other_count=0, package=["qing-zip.exe"], os=["ntdll.dll"]),
                  window=dict(rect=[10, 10, 1300, 986], client=[0, 0, 1280, 960],
                              window_class="Zed::Window", monitor="test", dpi=144, hz=100),
                  lifetime_ms=2100, accepted=success, wheel_ms=list(range(0, 1500, 10)),
                  wheel_interval_ms=distribution([10] * 149), **analyze(events, 0, 15000000, 100))
    sample = dict(debug=False, build="A", scripts={"passive_checks.py": CHECKSUM}, archive_sha256="c" * 64,
                  gpu_reference=dict(source_sha256="d" * 64, engines=[ENGINE]),
                  mode_name="visible" if visible else "private", complete=True, observation=result)
    if visible:
        result.update(supervisor=dict(min_idle_ms=MIN_IDLE_MS, checks=500,
                                      max_poll_ms=5.3, guard_tripped=False))
        sample.update(started="2026-01-01T01:00:00Z", finished="2026-01-01T01:00:03Z",
                      preflight_sha256=CHECKSUM)
    else:
        result.update(desktop="QzBench"+"a"*32, webview_instrumented=False)
        sample.update(started="2026-01-01T00:00:00Z", finished="2026-01-01T00:00:03Z")
    return sample


class PassiveReceipts(unittest.TestCase):
    def test_preflight_rechecks_style_trace_and_display(self):
        base = passive_record()
        self.assertFalse(validate_private(base, base)["accepted"])
        for mutate in (
            lambda r: r["before"].update(extended_style="0x80"),
            lambda r: r["after"].update(extended_style="0x8200188"),
            lambda r: r["trace"].update(job_total_after=3),
            lambda r: r["trace"].update(stop_status=1),
            lambda r: r["trace"].update(query_after_stop=0),
            lambda r: r["trace"].update(images={"456": "other.exe"}),
            lambda r: r.update(webview_instrumented=True),
            lambda r: r["mode"].update(period_ms=11.),
            lambda r: r["mode"].update(signal_hz=[100, 0]),
            lambda r: r.update(accepted=True),
            lambda r: r["streams"][0]["intervals_ms"].pop(),
            lambda r: r["wheel_ms"].pop(),
            lambda r: r.update(first_after=100000),
        ):
            data = deepcopy(base)
            mutate(data["observation"])
            with self.assertRaises(RuntimeError):
                validate_private(data, base)

    def test_pdh_counters_belong_to_measured_job_and_active_adapter(self):
        base = passive_record()
        for mutate in (
            lambda g: g.update(max_engine_percent=0.),
            lambda g: g.update(active_adapter_paths=2),
            lambda g: g.update(observed=2),
            lambda g: g.update(seconds=.0001),
            lambda g: g.update(matched={"456": 0}),
            lambda g: g["per_pid"].update({"987": {ENGINE: 2.25}}),
            lambda g: g.update(per_pid={"456": {ENGINE: float("nan")}}),
            lambda g: g.update(per_pid={"456": {"*": 2.25}}),
        ):
            data = deepcopy(base)
            mutate(data["observation"]["gpu"])
            with self.assertRaises(RuntimeError):
                validate_private(data, base)

    def test_visible_requires_exact_private_receipt_and_successful_stream(self):
        base, followup = passive_record(), passive_record(True)
        self.assertTrue(validate_visible(base, CHECKSUM, followup)["accepted"])
        with self.assertRaisesRegex(RuntimeError, "Insufficient Present"):
            validate_visible(base, CHECKSUM, passive_record(True, success=False))
        for key, value in (("archive_sha256", "f" * 64), ("preflight_sha256", "f" * 64),
                           ("started", base["started"]), ("mode_name", "private")):
            with self.assertRaises(RuntimeError):
                validate_visible(base, CHECKSUM, {**followup, key: value})
        for mutate in (
            lambda r: r.update(desktop="QzBench"+"a"*32),
            lambda r: r["window"].update(dpi=192),
            lambda r: r["trace"].update(name=base["observation"]["trace"]["name"]),
            lambda r: r["supervisor"].update(checks=0),
            lambda r: r["supervisor"].update(max_poll_ms=88),
            lambda r: r["supervisor"].update(min_idle_ms=5),
            lambda r: r["supervisor"].update(guard_tripped=True),
        ):
            data = deepcopy(followup)
            mutate(data["observation"])
            with self.assertRaises(RuntimeError):
                validate_visible(base, CHECKSUM, data)

    def test_gpu_reference_requires_candidate_identity(self):
        from hashlib import sha256
        from passive_scroll import ROOT
        path = ROOT / "evidence" / "gpu" / "run.json"
        sample = json.dumps(dict(complete=True, controls=dict(cases=["large"]),
                            builds=dict(candidate=dict(sha256="old", package={})), trials=[])).encode()
        with (patch.object(Path, "resolve", return_value=path),
              patch.object(Path, "read_bytes", return_value=sample),
              patch("passive_scroll.reference", return_value=dict(source_sha256=sha256(sample).hexdigest()))):
            with self.assertRaisesRegex(RuntimeError, "differs"):
                reviewed_gpu(path, dict(sha256="new", package={}))
            with self.assertRaisesRegex(RuntimeError, "stable"):
                reviewed_gpu(path, dict(sha256="old", package={}))


if __name__ == "__main__":
    unittest.main()
