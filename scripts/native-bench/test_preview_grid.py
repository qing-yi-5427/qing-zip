"""Ordinary temporary ZIPs and synthetic counters only. No GUI process."""
from pathlib import Path
import tempfile
import unittest
import zipfile
from types import SimpleNamespace

from preview_grid import (
    Access, DATA, FIRST, MEASURES, METHODS, anchors, digest, measures, near, plan, sample, summary,
)
from preview_integrity import BAD_IMAGE, BAD_TEXT, EXPECTED, GOOD_TEXT, mixed


class PreviewGrid(unittest.TestCase):
    def test_only_two_deliberate_crc_mismatches_and_a_valid_descriptor_control(self):
        for method, descriptor in [(zipfile.ZIP_STORED, False),
                                   (zipfile.ZIP_DEFLATED, False),
                                   (zipfile.ZIP_DEFLATED, True)]:
            with self.subTest(method=method, descriptor=descriptor), \
                    tempfile.TemporaryDirectory(prefix="qing-preview-integrity-") as folder:
                with zipfile.ZipFile(mixed(Path(folder), method, descriptor)) as z:
                    self.assertEqual(len(z.infolist()), 4)
                    for m in z.infolist():
                        self.assertEqual(m.compress_type, method)
                        self.assertEqual(bool(m.flag_bits & 8), descriptor)
                        if not descriptor and m.filename in (BAD_IMAGE, BAD_TEXT):
                            with self.assertRaisesRegex(zipfile.BadZipFile, "CRC"):
                                z.read(m)
                        else:
                            self.assertEqual(len(z.read(m)), m.file_size)
                    text = z.read(GOOD_TEXT).decode()
                    self.assertTrue(text.startswith(EXPECTED) and text.endswith("END-OF-TEXT"))

    def test_reproducible_store_and_deflate(self):
        hashes = []
        for _ in range(2):
            with tempfile.TemporaryDirectory(prefix="qing-preview-grid-") as folder:
                hashes.append([digest(sample(Path(folder), method)) for method in METHODS])
        self.assertEqual(hashes[0], hashes[1])
        self.assertNotEqual(hashes[0][0], hashes[0][1])
        self.assertFalse(any(near(a, b) for a in DATA.values()
                             for b in DATA.values() if a != b))
        self.assertEqual(len(DATA), len(set(DATA.values())))

    def test_geometry_excludes_short_and_clipped_rows(self):
        def entry(index, top, bottom):
            return SimpleNamespace(role=Access.ENTRY, name=list(DATA)[index],
                                   rect=(300, top, 490, bottom))
        points = anchors([entry(0, 240, 420), entry(1, 425, 470), entry(2, 980, 1160)],
                         1.5, 1170, (11, 45))
        self.assertEqual(points, {FIRST: [406, 355]})
        with self.assertRaisesRegex(RuntimeError, "Duplicate"):
            anchors([entry(0, 240, 420)] * 2, 1.5, 1170, (11, 45))

    def test_phase_accounting_and_rollbacks(self):
        initial = dict(TotalProcesses=5, TotalKernelTime=1000, TotalUserTime=4000)
        final = dict(TotalProcesses=11, TotalKernelTime=3000, TotalUserTime=12000)
        self.assertEqual(measures(initial, final), dict(process_starts=6, job_cpu_ms=1.))
        with self.assertRaisesRegex(RuntimeError, "backwards"):
            measures(final, initial)

    def test_pairs_are_interleaved_and_calibration_never_counts(self):
        builds = dict(baseline={}, candidate={})
        rows = []
        for rep, method, role in plan(builds, 3):
            rows.append(dict(round=rep, method=method, role=role, compilers_initial=[],
                             compilers_final=[], **dict.fromkeys(MEASURES, rep or 99)))
        sequence = [r["role"] for r in rows if r["method"] == "store"]
        self.assertEqual(sequence[2:4], ["baseline", "candidate"])
        self.assertEqual(sequence[4:6], ["candidate", "baseline"])
        report = dict(builds=builds, rounds=3, trials=rows)
        for outcome in summary(report).values():
            self.assertEqual(outcome["complete_ms"], dict(n=3, median=2, p95=3, p99=3, maximum=3))
        rows.pop()
        with self.assertRaisesRegex(RuntimeError, "Missing"):
            summary(report)


if __name__ == "__main__":
    unittest.main()
