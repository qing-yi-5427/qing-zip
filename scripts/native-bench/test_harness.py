"""Regression checks for the harness. No applications or system integrations run."""
from __future__ import annotations

import os
from pathlib import Path
import tempfile
import time
import unittest
from unittest import mock
import zipfile

from PIL import Image, ImageDraw

import benchmark
from host import digest, environment, temporary_data
import inventory
from metrics import distribution
from throughput import check_tree, check_zip
from verify import count_matches, count_text, validate_tree


class ParityCoverage(unittest.TestCase):
    def test_windows_archive_line_endings_keep_the_same_inventory(self):
        with mock.patch.dict(os.environ, GIT_CONFIG_COUNT="1",
                             GIT_CONFIG_KEY_0="core.autocrlf", GIT_CONFIG_VALUE_0="true"):
            self.assertEqual(inventory.inventory(inventory.sources()), self.scope)

    @classmethod
    def setUpClass(cls):
        cls.scope = inventory.inventory(inventory.sources())
        cls.doc = inventory.PARITY.read_text(encoding="utf-8")

    def test_audited_scope(self):
        self.assertEqual(len(self.scope["commands"]), 97)
        self.assertEqual(len(self.scope["frontend"]), 22)
        self.assertEqual(self.scope["unreferenced_scripts"], ["file-workspace.js"])
        self.assertEqual(len(self.scope["create_formats"]), 20)
        self.assertGreaterEqual(inventory.check_doc(self.doc, self.scope), 82)

    def test_duplicate_or_missing_command(self):
        for replacement in ("", "`pick_files` `pick_files`"):
            with self.subTest(replacement=replacement):
                with self.assertRaisesRegex(ValueError, "Command pick_files"):
                    inventory.check_doc(self.doc.replace("`pick_files`", replacement), self.scope)

    def test_zip_is_distinct_from_zipx_and_prose(self):
        omitted = "\n".join(line.replace("`zip`", "") if line.startswith("| C03 |") else line
                            for line in self.doc.splitlines())
        with self.assertRaisesRegex(ValueError, "Unreferenced create format zip"):
            inventory.check_doc(omitted, self.scope)

    def test_omitted_script_and_bare_pass_are_rejected(self):
        with self.assertRaisesRegex(ValueError, "file-workspace"):
            inventory.check_doc(self.doc.replace("file-workspace.js", "old-file-workspace.js"),
                                self.scope)
        with self.assertRaisesRegex(ValueError, "Missing status"):
            inventory.check_doc(self.doc.replace("| NOT RUN |", "| PASS |", 1), self.scope)


class DisposableData(unittest.TestCase):
    def test_environment_filter_and_marker(self):
        hostile = {"WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": "--old",
                   "QING_ZIP_FOO": "old", "OPEN_ARCHIVE_PROFILE": "old"}
        # Replacing the mapping avoids clearing empty Git environment values
        # when os.putenv restores all process variables on Windows.
        with temporary_data() as root, mock.patch.object(os, "environ", {**os.environ, **hostile}):
            profile = root / "profile"
            env = environment(profile, False, None)
            self.assertEqual(env["QING_ZIP_ISOLATED"], "1")
            self.assertFalse(set(hostile) & env.keys())
            for key in ("TEMP", "TMP", "APPDATA", "LOCALAPPDATA", "WEBVIEW2_USER_DATA_FOLDER"):
                self.assertEqual(Path(env[key]).parent, profile)
            self.assertEqual(env, environment(profile, False, None))
            other = root / "other"
            other.mkdir()
            (other / "unrelated.txt").write_bytes(b"preserve")
            with self.assertRaisesRegex(RuntimeError, "Existing profile"):
                environment(other, False, None)
            self.assertEqual(list(other.iterdir()), [other / "unrelated.txt"])
        self.assertFalse(root.exists())

    def test_archives_are_deterministic_and_independently_checked(self):
        with temporary_data() as a, temporary_data() as b:
            source = benchmark.fixture(a, "archive")
            self.assertEqual(digest(source), digest(benchmark.fixture(b, "archive")))
            with zipfile.ZipFile(source) as stream:
                self.assertEqual(len(stream.namelist()), benchmark.SIZES["archive"])
                self.assertEqual(stream.namelist()[0], benchmark.MARKER)
                target = a / "extracted"
                stream.extractall(target)  # Only above generated files.
            manifest = {p.name: [p.stat().st_size, digest(p)] for p in target.iterdir()}
            check_tree(target, manifest)
            check_zip(source, manifest)
            (target / benchmark.MARKER).write_bytes(b"modified")
            with self.assertRaisesRegex(RuntimeError, "contents differ"):
                check_tree(target, manifest)
            manifest.pop(benchmark.MARKER)
            with self.assertRaisesRegex(RuntimeError, "member count"):
                check_zip(source, manifest)

    def test_ordinary_empty_directory_is_detected(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder)
            (path / "extra").mkdir()
            with self.assertRaisesRegex(RuntimeError, "directory set"):
                check_tree(path, {})

    def test_quick_extract_waits_for_the_actual_final_name(self):
        with temporary_data() as root:
            archive = benchmark.fixture(root, "quick")
            target = archive.with_suffix("")
            with zipfile.ZipFile(archive) as stream:
                names = stream.namelist()
                stream.extractall(target)
            final = [target / name for name in names]
            staged = [*final[:-1], target / ".qing-zip-output-test"]
            app = mock.Mock(start=time.perf_counter())
            app.alive.return_value = True
            result = {}
            with mock.patch.object(Path, "iterdir", side_effect=[staged, final, final]):
                benchmark.check_quick(archive, app, result, set(names))
            self.assertEqual(result["verified_files"], len(names))
            self.assertEqual(result["pending_name_samples"][0]["missing"], [names[-1]])
            self.assertEqual(result["pending_name_samples"][0]["extra"], [staged[-1].name])


class Metrics(unittest.TestCase):
    def test_row_labels_do_not_substitute_for_an_item_count(self):
        window = {"client": [0, 0, 1650, 1200], "dpi": 144}
        sample = Image.new("RGB", (1672, 1213), "white")
        ink = ImageDraw.Draw(sample)
        ink.rectangle((432, 312, 510, 345), fill="black")
        with self.assertRaisesRegex(RuntimeError, "No item count"):
            count_text(sample, "candidate", window)
        ink.rectangle((49, 1170, 77, 1187), fill="black")
        expected = count_text(sample, "candidate", window)
        ink.rectangle((33, 1165, 42, 1175), fill="#eeeeee")
        self.assertTrue(count_matches(count_text(sample, "candidate", window), expected))
        ink.rectangle((84, 1171, 87, 1186), fill="black")
        self.assertFalse(count_matches(count_text(sample, "candidate", window), expected))
        with self.assertRaisesRegex(RuntimeError, "No item count"):
            count_text(sample, "baseline", window)
        ink.rectangle((361, 1130, 392, 1140), fill="black")
        count_text(sample, "baseline", window)
        with self.assertRaisesRegex(RuntimeError, "Recalibrate"):
            count_text(sample, "baseline", {**window, "dpi": 96})

    def test_home_crop_rejects_chrome_only_and_wrong_layout(self):
        chrome = Image.new("RGB", (1672, 1213), "white")
        ImageDraw.Draw(chrome).rectangle((0, 0, 1650, 76), fill="blue")
        for role, other, rect in (("candidate", "baseline", (790, 605, 980, 655)),
                                  ("baseline", "candidate", (530, 200, 615, 235))):
            ready = chrome.copy()
            ImageDraw.Draw(ready).rectangle(rect, fill="black")
            template = benchmark.signal_crop(ready, role)
            self.assertGreater(benchmark.visual_difference(chrome, template, role), .7)
            self.assertEqual(benchmark.visual_difference(ready, template, role), 0)
            self.assertEqual(benchmark.visual_difference(chrome,
                             benchmark.signal_crop(ready, other), other), 0)

    def test_durations_and_nearest_rank(self):
        self.assertEqual(distribution(range(1, 101)),
                         dict(n=100, median=50.5, p95=95, p99=99, maximum=100))
        self.assertIsNone(distribution([]))
        self.assertEqual(distribution([8, 2, 3, 4])["median"], 3.5)

    def test_exclude_calibration_and_failed_run(self):
        common = dict(case="quick", build="baseline", phase="warm", exit=0,
                      all_paths_observed_ms=75)
        report = benchmark.summary([common, {**common, "phase": "calibration"},
                                    {**common, "exit": 1}])
        self.assertEqual(report, {"quick/warm/baseline": {
            "all_paths_observed_ms": distribution([75])}})

    def test_tree_requires_complete_totals_and_expected_runtime(self):
        rss = dict(private_bytes=10, private_ws_bytes=7, ws_bytes=13)
        root = dict(pid=123, image="qing-zip.exe", created=1, **rss)
        snap = dict(members=[root], member_count=1, **rss)
        row = dict(pid=123, build="candidate", idle=dict(
            before=snap, after=snap, stable_processes=True,
            seconds=1, cpu_seconds=.25, core_percent=25, gpu={"unavailable": "absent"}))
        validate_tree(row)
        with self.assertRaisesRegex(RuntimeError, "Unexpected WebView2"):
            validate_tree({**row, "build": "baseline"})
        with self.assertRaisesRegex(RuntimeError, "Incomplete"):
            validate_tree({**row, "pid": 42})
        snap["private_ws_bytes"] = 1
        with self.assertRaisesRegex(RuntimeError, "Inconsistent"):
            validate_tree(row)


if __name__ == "__main__":
    unittest.main()
