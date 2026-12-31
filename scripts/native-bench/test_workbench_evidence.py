"""Offline receipt checks. All files are ordinary temporary test data."""
import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image, ImageDraw

from audit_workbench import audit, digest, launch, ORIGINAL
from workbench_record import Checkpoints, save_image


class WorkbenchReceipt(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.folder = "workbench/check"
        self.case = self.root / self.folder / "archive"
        self.case.mkdir(parents=True)
        png = Image.new("RGB", (64, 64), "white")
        ImageDraw.Draw(png).rectangle((12, 12, 25, 25), fill="black")
        self.image = self.case / "01-action.png"
        png.save(self.image)
        self.run = dict(pid=2, exit=0, children_after_grace=[], webview_instrumented=False,
                        desktop="QzBench" + "e" * 32, window={"dpi": 144, "hz": 160},
                        captures=[dict(image=self.image.name, sha256=digest(self.image))])
        self.data = dict(hash="b" * 64, binary="qing-zip.exe",
                         cases={"archive": dict(status="passed", runs=[self.run])})

    def read(self):
        (self.case.parent / "workbench.json").write_text(json.dumps(self.data), encoding="utf-8")
        return audit(self.root, self.folder, pixels=True)

    def test_interrupted_run_cannot_certify_a_subset(self):
        out = self.case.parent
        log = Checkpoints(out, self.data, ["archive", "missing"])
        log.save("archive", self.data["cases"]["archive"])
        before = (self.case / "case.json").read_bytes()
        with self.assertRaisesRegex(ValueError, "Incomplete"):
            log.finish(self.data)
        self.assertFalse((out / "workbench.json").exists())
        with self.assertRaisesRegex(ValueError, "checkpoint"):
            self.read()
        self.assertEqual((self.case / "case.json").read_bytes(), before)
        with self.assertRaises(FileExistsError):
            Checkpoints(out, self.data, ["archive"])

    def test_durable_plan_and_checkpoint_match_full_receipt(self):
        out = self.case.parent
        self.data.update(display=[{"size": (2560, 1440), "description": "外接屏幕"}])
        log = Checkpoints(out, self.data, ["archive"])
        log.save("archive", self.data["cases"]["archive"])
        log.finish(self.data)
        self.assertEqual(audit(self.root, self.folder, pixels=True)[1], {"archive"})
        with self.assertRaises(FileExistsError):
            log.finish(self.data)
        checkpoint = self.case / "case.json"
        checkpoint.write_bytes(bytes(checkpoint.stat().st_size))
        with self.assertRaisesRegex(ValueError, "checkpoint changed"):
            audit(self.root, self.folder)

    def test_altered_run_and_out_of_order_cases_fail(self):
        log = Checkpoints(self.case.parent, self.data, ["archive"])
        with self.assertRaisesRegex(ValueError, "Unplanned"):
            log.save("other", {"status": "passed"})
        with self.assertRaisesRegex(ValueError, "unfinished"):
            log.save("archive", {"status": "started"})
        log.save("archive", self.data["cases"]["archive"])
        with self.assertRaisesRegex(ValueError, "Unplanned"):
            log.save("archive", self.data["cases"]["archive"])
        with self.assertRaisesRegex(ValueError, "planned"):
            log.finish({**self.data, "hash": "c" * 64})
        self.assertFalse((self.case.parent / "workbench.json").exists())

    def test_capture_is_write_once(self):
        image = Image.new("RGB", (32, 24), "green")
        file = self.case / "new.png"
        save_image(file, image)
        before = digest(file)
        with self.assertRaises(FileExistsError):
            save_image(file, Image.new("RGB", (32, 24), "red"))
        self.assertEqual(digest(file), before)

    def test_unique_scenario_directories(self):
        for names in ([], ["a", "A"], ["../new"], ["x/y"], ["a.b"]):
            with self.assertRaisesRegex(ValueError, "unsafe"):
                Checkpoints(self.case.parent, self.data, names)

    def test_exact_set_and_digests(self):
        _, cases, counts, _ = self.read()
        self.assertEqual(cases, {"archive"})
        self.assertEqual(counts["indexed"], 1)
        extra = self.case / "other.png"
        extra.write_bytes(self.image.read_bytes())
        with self.assertRaisesRegex(ValueError, "PNG set"):
            self.read()
        extra.unlink()
        self.image.write_bytes(b"x")
        with self.assertRaisesRegex(ValueError, "digest"):
            self.read()
        self.image.unlink()
        with self.assertRaisesRegex(ValueError, "PNG set"):
            self.read()

    def test_no_partial_jobs_or_false_passes(self):
        for update in (dict(secondary=[dict(pid=3, exit=2)]), dict(forced_cleanup=True),
                       dict(exit=1), dict(children_after_grace=[3]), dict(desktop="Default")):
            with self.assertRaises(ValueError):
                launch({**self.run, **update})
        self.data["cases"]["archive"]["status"] = "failed"
        with self.assertRaisesRegex(ValueError, "Failed"):
            self.read()

    def test_legacy_binds_original_and_uses_separate_instrumentation(self):
        old = {**self.run, "sha256": ORIGINAL, "webview_instrumented": True}
        launch(old, legacy=True)
        with self.assertRaisesRegex(ValueError, "Job"):
            launch(old)
        with self.assertRaisesRegex(ValueError, "source"):
            launch({**old, "sha256": "a" * 64}, legacy=True)

    def test_f6_requires_fixture_and_page_size(self):
        self.run.update(case="archive", count=121, page_rows=14, outputs={"result": "checked"},
                        captures={self.image.name: {"sha256": digest(self.image)}})
        path = self.case.parent / "receipt.json"
        for rows in (14, 15):
            self.run["page_rows"] = rows
            path.write_text(json.dumps(dict(complete=True, build=dict(sha256="b" * 64),
                                           trials=[self.run])), encoding="utf-8")
            if rows == 14:
                self.assertEqual(audit(self.root, self.folder)[1], {"archive"})
            else:
                with self.assertRaisesRegex(ValueError, "PageUp"):
                    audit(self.root, self.folder)


if __name__ == "__main__":
    unittest.main()
