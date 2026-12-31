"""Round-trip the staged x64 resources without building or running the application."""
import hashlib
import json
import re
import shutil
import tempfile
import unittest
import zipfile
from pathlib import Path

from slim_resources import NON_NOTICE_TREES, ZPAQ_SOURCE_FILES, _stage_licenses, stage_resources


ROOT = Path(__file__).resolve().parents[1]


def files(directory):
    return {p.relative_to(directory).as_posix(): p.read_bytes()
            for p in directory.rglob("*") if p.is_file()}


class Resources(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        temp = tempfile.TemporaryDirectory(prefix="qing-zip-docs-")
        cls.addClassCleanup(temp.cleanup)
        cls.stage = Path(temp.name)
        runtime = cls.stage / "runtime/zpaq"
        runtime.mkdir(parents=True)
        for name in ("COPYING", "SOURCE.json", "qzip-zpaq.exe"):
            shutil.copyfile(ROOT / "runtime/zpaq" / name, runtime / name)
        stage_resources(ROOT, cls.stage)

    def test_readme_images_are_local_and_screenshots_are_unchanged(self):
        from PIL import Image
        readme = (self.stage / "README.md").read_text(encoding="utf-8")
        guide = (ROOT / "docs/legacy/README.md").read_text(encoding="utf-8")
        self.assertEqual(readme.replace(".webp)", ".png)"), guide.replace("../../", ""))
        paths = set(re.findall(r'(?:src="|\]\()assets/([^")]+)', readme))
        assets = files(self.stage / "assets")
        self.assertEqual(set(assets), paths)
        self.assertEqual(assets.pop("qing-zip.png"), (ROOT / "qzip-gui/frontend/app-icon.png").read_bytes())
        for name in assets:
            with Image.open(self.stage / "assets" / name) as output, Image.open((ROOT / "assets" / name).with_suffix(".png")) as source:
                self.assertEqual(output.size, source.size)
                self.assertEqual(output.convert("RGBA").tobytes(), source.convert("RGBA").tobytes())

    def test_all_notices_can_be_restored_exactly_from_the_readable_text(self):
        original = files(ROOT / "licenses")
        staged = files(self.stage / "licenses")
        inventory = staged.pop("THIRD-PARTY-NOTICES.txt")
        self.assertTrue(inventory.endswith(original.pop("THIRD-PARTY-NOTICES.txt")))
        self.assertIn(b"rust-notices.zip", inventory)
        self.assertIn(b"runtime/zpaq/sources.zip", inventory)
        staged.pop("rust-notices.zip")
        expected = {name: data for name, data in original.items()
                    if not any(("licenses/" + name).startswith(tree + "/") for tree in NON_NOTICE_TREES)
                    and "__pycache__" not in Path(name).parts and not name.endswith(".pyc")
                    and Path(name).name != "generate.py"}

        with zipfile.ZipFile(self.stage / "licenses/rust-notices.zip") as archive:
            self.assertEqual(set(archive.namelist()), {"index.json", "RUST-LICENSES.txt"})
            text = archive.read("RUST-LICENSES.txt")
            text.decode("utf-8")
            records = json.loads(archive.read("index.json"))
        self.assertEqual(len(records), len({v for k, v in expected.items() if k.startswith("rust/")}))
        end = 0
        for record in records:
            start = record["offset"]
            self.assertGreater(start, end)
            heading = text[end:start].decode("utf-8").splitlines()
            end = start + record["size"]
            data = text[start:end]
            self.assertEqual(hashlib.sha256(data).hexdigest(), record["sha256"])
            for name in record["paths"]:
                self.assertIn(name, heading)
                self.assertNotIn(name, staged)
                staged[name] = data
        self.assertEqual(set(staged), set(expected))
        for name, data in expected.items():
            self.assertEqual(staged[name], data, name)

    def test_zpaq_build_tree_and_standalone_notices_are_complete(self):
        source = ROOT / "runtime/zpaq"
        packaged = files(self.stage / "runtime/zpaq")
        self.assertEqual(set(packaged), {"COPYING", "SOURCE.json", "qzip-zpaq.exe", "sources.zip"})
        for name in ("COPYING", "SOURCE.json", "qzip-zpaq.exe"):
            self.assertEqual(packaged[name], (source / name).read_bytes())
        manifest = json.loads(packaged["SOURCE.json"])
        required = set(manifest["patched_source_sha256"]) | {"Makefile", "readme.txt", "zpaq.pod"}
        self.assertEqual(ZPAQ_SOURCE_FILES, {Path("zpaq") / name for name in required})
        with zipfile.ZipFile(self.stage / "runtime/zpaq/sources.zip") as archive:
            self.assertEqual(set(archive.namelist()), required | {"COPYING", "SOURCE.json"})
            for name in archive.namelist():
                self.assertEqual(archive.read(name), (source / name).read_bytes(), name)
            for name, digest in manifest["patched_source_sha256"].items():
                self.assertEqual(hashlib.sha256(archive.read(name)).hexdigest(), digest, name)

    def test_both_archives_are_reproducible(self):
        with tempfile.TemporaryDirectory(prefix="qing-zip-docs-repeat-") as directory:
            second = Path(directory)
            stage_resources(ROOT, second)
            for name in ("licenses/rust-notices.zip", "runtime/zpaq/sources.zip"):
                self.assertEqual((self.stage / name).read_bytes(), (second / name).read_bytes())

    def test_missing_or_unreadable_notice_fails_packaging(self):
        with tempfile.TemporaryDirectory(prefix="qing-zip-docs-invalid-") as directory:
            # Hosted Windows TEMP can contain an 8.3 alias (e.g. RUNNER~1).
            # Match the resolved project root used by the real packager.
            root = Path(directory).resolve(strict=True)
            (root / "licenses/rust").mkdir(parents=True)
            (root / "licenses/THIRD-PARTY-NOTICES.txt").write_bytes(b"  Notices: rust/NOTICE\n")
            stage = root / "missing"
            stage.mkdir()
            with self.assertRaisesRegex(ValueError, "rust/NOTICE"):
                _stage_licenses(root, stage)
            (root / "licenses/rust/NOTICE").write_bytes(b"\xff")
            stage = root / "invalid"
            stage.mkdir()
            with self.assertRaises(UnicodeDecodeError):
                _stage_licenses(root, stage)


if __name__ == "__main__":
    unittest.main()
