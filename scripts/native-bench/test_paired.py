"""Paired observation checks with synthetic images and isolated fixtures."""
from __future__ import annotations

from io import BytesIO
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock

from PIL import Image, ImageDraw

from audit_pair import cohort, first_response, measurement_cohort, readings
from benchmark import measurement_sources
from host import digest
from native_access import Access, Item
import dark_surfaces
import paired_ui
from scenes import native_state, theme_reference
from transition import Transition, matched


def pattern(number):
    canvas = Image.new("RGB", (900, 600), "white")
    pencil = ImageDraw.Draw(canvas)
    for i in range(number):
        y = 30 + 48*i
        pencil.rectangle((40, y, 140, y+8), fill="black")
        pencil.rectangle((160, y, 300, y+8), fill="black")
    return canvas


class ThemeCalibrationTests(unittest.TestCase):
    @mock.patch("scenes.time.sleep")
    def test_a_single_quiet_interval_cannot_pin_an_intermediate_tint(self, delay):
        transient = Image.new("RGB", (240, 120), "#343434")
        settled = Image.new("RGB", (240, 120), "#323232")
        sequence = iter((transient, transient, settled, settled, settled))
        data = {}
        self.assertIs(theme_reference(lambda: next(sequence), data), settled)
        self.assertEqual(data["calibration_deltas"], [0, 2, 0, 0])
        self.assertEqual(delay.call_args_list, [mock.call(.125)] * 4)

    @mock.patch("scenes.time.sleep")
    def test_unstable_calibration_must_fail(self, _):
        series = iter([pattern(1), pattern(9)] * 7)
        with self.assertRaises(TimeoutError):
            theme_reference(lambda: next(series), {})
        series = iter((pattern(1), Image.new("RGB", (899, 600))))
        with self.assertRaisesRegex(RuntimeError, "Geometry"):
            theme_reference(lambda: next(series), {})


class RegisteredSurfaceTests(unittest.TestCase):
    def test_exact_alternate_needs_all_pixels_and_unchanged_regions(self):
        light = Image.new("RGB", (600, 300), "#eeeeee")
        dark = Image.new("RGB", light.size, "#202020")
        other = Image.new("RGB", light.size, "#222222")
        change = Transition(light, dark)
        frames = {"earlier": other}
        score = change.compare(other)
        self.assertFalse(matched(score))
        self.assertEqual(dark_surfaces.exact_match(frames, score, other), "earlier")
        raw = BytesIO()
        other.save(raw, "PNG")
        with Image.open(raw) as restored:
            self.assertEqual(dark_surfaces.exact_match(frames, score, restored), "earlier")
        self.assertIsNone(dark_surfaces.exact_match(frames, score, other.convert("L")))
        near = other.copy()
        near.putpixel((0, 0), (35, 34, 34))
        self.assertIsNone(dark_surfaces.exact_match(frames, change.compare(near), near))
        for invalid in (None, [.16, 2, 0], [.01, 2, .71], [.01, 1.4, 0]):
            self.assertIsNone(dark_surfaces.exact_match(frames, invalid, other))
        self.assertIsNone(dark_surfaces.exact_match({}, score, other))

    def test_extra_surface_keeps_primary_score_and_saves_full_capture(self):
        before = Image.new("RGB", (200, 120), "#eeeeee")
        primary = Image.new("RGB", before.size, "#222222")
        alternate = Image.new("RGB", before.size, "#242424")
        change = Transition(before, primary)
        app = mock.Mock()
        app.capture.side_effect = [before, alternate]
        row, step, pending = {"rep": 4}, {}, []
        paired_ui.sample(app, 0, paired_ui.time.perf_counter(), change, step, "dark",
                         row, None, pending, {"other": alternate})
        self.assertEqual(pending, [("dark", alternate)])
        self.assertEqual(step["exact_dark"], "other")
        self.assertEqual(step["readings"][-1][2], change.compare(alternate))
        with self.assertRaisesRegex(RuntimeError, "first pixel"):
            readings(step)
        self.assertGreater(readings(step, verified_alternate=True), 0)
        step["readings"][0][2] = change.compare(primary)
        with self.assertRaisesRegex(RuntimeError, "first pixel"):
            readings(step, verified_alternate=True)

    def test_declarations_have_bounded_scope(self):
        pin = ("baseline", "large", "ab01-paired-02", "1" * 64)
        valid = dark_surfaces.declarations([pin], ["large"])
        self.assertEqual(valid["baseline/large"], {pin[2]: pin[3]})
        for bad in ((pin, pin), (("baseline", "archive", *pin[2:]),),
                    ((*pin[:2], "../other", pin[3]),), ((*pin[:3], "bad"),)):
            with self.assertRaises(RuntimeError):
                dark_surfaces.declarations(bad, ["large"])


class TransitionTests(unittest.TestCase):
    def test_requires_actual_change_and_geometry(self):
        original, after = pattern(9), pattern(1)
        scene = Transition(original, after)
        self.assertFalse(matched(scene.compare(original)))
        self.assertTrue(matched(scene.compare(after)))
        self.assertFalse(matched(scene.compare(after.crop((0, 0, 899, 600)))))
        with self.assertRaisesRegex(RuntimeError, "Insufficient"):
            Transition(original, original)

    def test_empty_filter_intermediate_fails_even_if_the_rest_matches(self):
        full, after, empty = pattern(9), pattern(1), pattern(0)
        self.assertTrue(matched(Transition(full, after).compare(empty)))
        region = [30, 10, 306, 50]
        scene = Transition(full, after, region)
        self.assertFalse(matched(scene.compare(empty)))
        self.assertTrue(matched(scene.compare(after)))
        with self.assertRaisesRegex(RuntimeError, "blank"):
            Transition(full, empty, region)

    def test_launch_order_and_sort_observation_are_independently_verified(self):
        row = dict(hwnd_ms=10, matched_ms=31, first_input_ms=35.012, sorted_ms=58.013,
                   steps={"sort_desc": dict(observed_ms=23.001)}, lifetime_ms=90,
                   observations=[[15, 5, 12], [31, 8, .1]], previous_unmatched_ms=15)
        first_response(row)
        with self.assertRaisesRegex(RuntimeError, "sequence"):
            first_response({**row, "first_input_ms": 30})
        with self.assertRaisesRegex(RuntimeError, "duration"):
            first_response({**row, "sorted_ms": 58.014})
        with self.assertRaisesRegex(RuntimeError, "first match"):
            first_response({**row, "previous_unmatched_ms": None})

    def test_first_threshold_and_gap_are_independently_verified(self):
        row = dict(observed_ms=31, previous_unmatched_ms=10,
                   readings=[[10, 7, [.9, 1, 0]], [31, 11, [.05, .3, 0]]])
        self.assertEqual(readings(row), 21)
        with self.assertRaisesRegex(RuntimeError, "bracket"):
            readings({**row, "previous_unmatched_ms": 5})
        row["readings"][0] = [10, 7, [.05, 1, 0]]
        with self.assertRaisesRegex(RuntimeError, "first pixel"):
            readings(row)
        row["readings"][0] = [10, 10.03, [.9, 1, 0]]
        with self.assertRaisesRegex(RuntimeError, "timing"):
            readings(row)

    def test_modal_focus_and_background_rows_are_reported(self):
        ui = mock.Mock()
        field = Item("保存到", Access.EDIT, (1, 2, 3, 4), True)
        row = Item("项目记录.txt", Access.ENTRY, (1, 2, 3, 4), True)
        ui.snapshot.return_value = [field, row]
        state = native_state(ui, "first_dialog", "archive")
        self.assertEqual(len(state["accessibility_findings"]), 2)
        ui.snapshot.return_value = [field]
        self.assertEqual(native_state(ui, "first_dialog", "archive")["accessibility_findings"], [])

    def test_diagnostic_never_produces_release_statistics(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            paired_ui.save(root, dict(complete=True, diagnostic=True, trials=[]))
            data = json.loads((root / "paired.json").read_text(encoding="utf-8"))
            self.assertNotIn("statistics", data)

    def test_build_identity_checks_missing_files(self):
        with tempfile.TemporaryDirectory() as folder:
            receipt = Path(folder) / "build.json"
            path = Path(folder) / "portable" / "qing-zip.exe"
            files = {"qing-zip.exe": "a", "runtime/r.dll": "b"}
            receipt.write_text(json.dumps(dict(target="x86_64-pc-windows-msvc", files=files)),
                               encoding="utf-8")
            with mock.patch.object(paired_ui, "binding", return_value={
                    "sha256": "a", "package": {"qing-zip.exe": "a"}}):
                with self.assertRaisesRegex(RuntimeError, "Candidate differs"):
                    paired_ui.build_binding(path, False)
                self.assertNotIn("build_json_sha256", paired_ui.build_binding(path, True))

    def test_driver_and_runpy_helpers_are_bound_across_receipts(self):
        scripts = measurement_sources()
        one = dict(scripts=scripts)
        measurement_cohort([one, one])
        measurement_cohort([{}, {}])  # Historical receipts.
        other = dict(scripts={**scripts, "unrelated_test.py": "0" * 64})
        measurement_cohort([one, other])
        for name in ("compare-slim-desktop.py", "benchmark-archive-browse.py",
                     "archive_process_metrics.py", "metrics.py", "paired_ui.py",
                     "dark_surfaces.py"):
            changed = dict(scripts={**scripts, name: "0" * 64})
            with self.assertRaisesRegex(RuntimeError, "measurement source"):
                measurement_cohort([one, changed])
            del changed["scripts"][name]
            with self.assertRaisesRegex(RuntimeError, "measurement source"):
                measurement_cohort([changed, one])

    def test_reports_cannot_mix_versions_machines_or_inputs(self):
        with tempfile.TemporaryDirectory() as folder:
            receipt = Path(folder) / "build.json"
            files = {"qing-zip.exe": "a", "qzip.exe": "b", "qzip-worker.exe": "w",
                     "runtime/zpaq/qzip-zpaq.exe": "z"}
            receipt.write_text(json.dumps(dict(target="x86_64-pc-windows-msvc", files=files)),
                               encoding="utf-8")
            candidates = dict(candidate=dict(package=files, sha256="a",
                                              build_json_sha256=digest(receipt)),
                              baseline=dict(package={"qing-zip.exe": "c", "obz.exe": "d",
                                                     "obz-worker.exe": "w", "runtime/zpaq/obz-zpaq.exe": "z"},
                                            sha256="c"))
            cli = dict(rounds=10, platform="desktop", builds={
                k: {**v, "sha256": v["package"]["obz.exe" if k == "baseline" else "qzip.exe"]} for k, v in candidates.items()})
            ui = dict(builds=candidates, cases=["archive", "large"], platform="desktop",
                      diagnostic=False, client=[1650, 1200], rounds=10,
                      trials=[dict(case="large", archive_sha256="L")])
            controls = dict(cases=["home", "quick", "large", "archive"], rounds=10,
                            client_pixels=ui["client"])
            gui = dict(builds=candidates, controls=controls, platform="desktop",
                       trials=ui["trials"])
            cohort(receipt, [gui], ui, cli)
            with self.assertRaisesRegex(RuntimeError, "environment"):
                cohort(receipt, [gui], ui, dict(cli, platform="other"))
            with self.assertRaisesRegex(RuntimeError, "archives differ"):
                other = dict(gui, trials=[dict(case="large", archive_sha256="M")])
                cohort(receipt, [other], ui, cli)
            with self.assertRaisesRegex(RuntimeError, "duplicate"):
                cohort(receipt, [gui, gui], ui, cli)
            with self.assertRaisesRegex(RuntimeError, "executable"):
                cli["builds"]["candidate"]["sha256"] = "X"
                cohort(receipt, [gui], ui, cli)


if __name__ == "__main__":
    unittest.main()
