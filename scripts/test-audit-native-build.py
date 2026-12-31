"""Offline regression checks. All temporary package files contain inert text."""
import hashlib
from pathlib import Path
import runpy
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch
import zipfile

from native_package import checksum, manifest, portable_zip, reviewed_layout

audit = runpy.run_path(str(Path(__file__).with_name("audit-native-build.py")))


class Review(unittest.TestCase):
    def test_known_gpui_sets_are_bound_to_patch_and_file_hashes(self):
        approved = audit["approved_patches"]
        gpui = audit["gpui"]
        self.assertEqual(approved(1, {}), (gpui.D3D,))
        for complete in gpui.RELEASE_SETS:
            metadata = [gpui.patch_metadata(p) for p in complete]
            self.assertEqual(approved(2, {"patches": metadata}), complete)
            for group in ([], metadata[1:], list(reversed(metadata)), [*metadata, metadata[0]]):
                with self.assertRaisesRegex(ValueError, "Unknown GPUI patch"):
                    approved(2, {"patches": group})
            metadata[-1]["changes"][0]["modified_sha256"] = "0" * 64
            with self.assertRaisesRegex(ValueError, "Unknown GPUI patch"):
                approved(2, {"patches": metadata})
        with self.assertRaisesRegex(ValueError, "Unknown GPUI receipt"):
            approved(3, {})

    def test_replay_uses_windows_order_and_exact_input_bytes(self):
        names = ("native/src/B.rs", "native/src/a.rs", "scripts/installer.nsi")
        ids = [bytes([n]) * 40 for n in b"abc"]
        listing = b"".join(b"100644 blob " + oid + b"\t" + name.encode() + b"\0"
                           for oid, name in zip(ids, names))
        hashes = {name: hashlib.sha256(name.encode()).hexdigest() for name in names}
        blobs = b""
        for n in (1, 0, 2):
            body = names[n].encode()
            blobs += ids[n] + b" blob %d\n" % len(body) + body + b"\n"
        index = "".join(f"{hashes[name]}  {name}\n" for name in (names[1], names[0]))
        replay = audit["committed_sources"]
        with patch.object(subprocess, "check_output", side_effect=[listing, blobs] * 2):
            actual = replay("a" * 40, {names[2]: hashes[names[2]]})
            self.assertEqual(actual, dict(files=2, sha256=hashlib.sha256(index.encode()).hexdigest()))
            with self.assertRaisesRegex(ValueError, "Changed packaging input"):
                replay("a" * 40, {names[2]: "0" * 64})
        with self.assertRaisesRegex(ValueError, "commit id"):
            replay("--help", {})

    def test_portable_and_sidecars_are_checked_separately(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            stage = root / "qing-zip-1.2.3-portable"
            for item in reviewed_layout():
                path = stage / item
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("inert", encoding="ascii")
            files = manifest(stage)
            portable = stage.with_name(stage.name + ".zip")
            portable_zip(stage, portable, files)
            sources = root / "qing-zip-1.2.3-engine-sources.zip"
            with zipfile.ZipFile(sources, "x") as bundle:
                bundle.writestr("README", b"sample")
            setup = root / "qing-zip-1.2.3-setup.exe"
            setup.write_bytes(b"inert")
            artifacts = {path.name: checksum(path) for path in [setup, sources, portable]}
            key = "scripts/native-payload.txt"
            layout = (Path(__file__).resolve().parents[1] / key).read_bytes()
            icons = {"zip": "fixture-icon"}
            receipt = dict(version="1.2.3", files=files, artifacts=artifacts,
                           start_commit="a"*40, inputs={key: hashlib.sha256(layout).hexdigest()},
                           document_icons=icons)
            review = audit["artifacts"]
            # The bundle contains inert text, not real PE files. Keep both
            # receipt comparisons active and verify the exact revision queried.
            show = self.enterContext(patch.object(subprocess, "check_output", return_value=layout))
            inspect = Mock(return_value=icons)
            self.enterContext(patch.dict(review.__globals__, document_icons=inspect))
            self.assertEqual(review(root, receipt), 1)
            self.assertEqual(show.call_args.args[0], ["git", "show", f"{'a'*40}:{key}"])
            inspect.assert_called_once_with(stage, stage / "qing-zip.exe")
            with self.assertRaisesRegex(ValueError, "Committed layout"):
                review(root, {**receipt, "inputs": {key: "0"*64}})
            with self.assertRaisesRegex(ValueError, "Different Explorer icons"):
                review(root, {**receipt, "document_icons": {}})
            sidecar = setup.with_name(setup.name + ".sha256")
            before = sidecar.read_bytes()
            sidecar.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "sidecar"):
                review(root, receipt)
            sidecar.write_bytes(before)
            with zipfile.ZipFile(portable, "a") as bundle:
                bundle.writestr("extra", b"sample")
            portable.with_name(portable.name + ".sha256").unlink()
            artifacts[portable.name] = checksum(portable)
            with self.assertRaisesRegex(ValueError, "portable ZIP members"):
                review(root, receipt)
            (stage / "qing-zip.exe").write_bytes(b"other")
            with self.assertRaisesRegex(ValueError, "portable files"):
                review(root, receipt)


if __name__ == "__main__":
    unittest.main()
