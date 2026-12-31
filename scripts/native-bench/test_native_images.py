"""Offline image-name checks with ordinary temporary bytes. No program is run."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from native_images import AB25, CURRENT, GUI, LEGACY_IMAGES, native_helpers, release_cli


class Images(unittest.TestCase):
    def test_manifest_digest_selects_the_archived_layout(self):
        self.assertEqual(native_helpers(AB25), LEGACY_IMAGES)
        self.assertEqual(native_helpers("0" * 64), CURRENT)
        for selected, unexpected in ((CURRENT, LEGACY_IMAGES), (LEGACY_IMAGES, CURRENT)):
            expected = {GUI, *selected}
            selected.check(expected)
            for name, stale in zip(selected, unexpected):
                with self.subTest(name=name):
                    with self.assertRaisesRegex(RuntimeError, "Missing packaged image"):
                        selected.check(expected - {name} | {stale})
                    with self.assertRaisesRegex(RuntimeError, "Unexpected packaged image"):
                        selected.check(expected | {stale.upper()})

    def test_runtime_comparison_preserves_zpaq_bytes(self):
        current = dict.fromkeys((GUI, *CURRENT), "original")
        old = dict.fromkeys((GUI, *LEGACY_IMAGES), "original")
        self.assertEqual(CURRENT.runtime(current), LEGACY_IMAGES.runtime(old))
        old[LEGACY_IMAGES.zpaq] = "changed"
        self.assertNotEqual(CURRENT.runtime(current), LEGACY_IMAGES.runtime(old))

    def test_unrelated_helpers_never_replace_the_selected_package(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            package = root / "dist/new/qing-zip-0.20.0-portable"
            files = {}
            for name in (GUI, *CURRENT):
                member = package / name
                member.parent.mkdir(exist_ok=True, parents=True)
                member.write_bytes(name.encode())
                files[name] = hashlib.sha256(name.encode()).hexdigest()
            (root / "scripts").mkdir()
            (root / "scripts/native-payload.txt").write_text("\n".join(files), encoding="utf8")
            record = dict(target="x86_64-pc-windows-msvc", version="0.20.0", files=files,
                          dirty=False, reused_existing_binaries=False,
                          start_commit="a" * 40, end_commit="a" * 40,
                          provenance=dict(images={k: files[k] for k in CURRENT.images}))
            (package.parent / "build.json").write_text(json.dumps(record), encoding="utf8")
            with patch("native_images.ROOT", root):
                self.assertEqual(release_cli(package / GUI), package / CURRENT.cli)
                with self.assertRaisesRegex(RuntimeError, "generation"):
                    release_cli(package / GUI, frozen=True)
                (package / CURRENT.cli).write_bytes(b"changed")
                with self.assertRaisesRegex(RuntimeError, "SHA-256 mismatch"):
                    release_cli(package / GUI)
                (package / LEGACY_IMAGES.cli).write_bytes(CURRENT.cli.encode())
                with self.assertRaisesRegex(RuntimeError, "Unexpected portable contents"):
                    release_cli(package / GUI)


if __name__ == "__main__":
    unittest.main()
