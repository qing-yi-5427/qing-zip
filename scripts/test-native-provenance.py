"""Offline native-build attribution checks using in-memory compiler messages."""
from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import native_gpui as gpui
import native_provenance as proof
from native_build import ARCHIVED_IMAGES, BIN, IMAGES, ROOT, build_commands, package_images


def fake(name):
    manifest, source = proof.ARTIFACTS[name]
    library = name == "gpui"
    return dict(reason="compiler-artifact", manifest_path=str(ROOT / manifest),
                profile=dict(test=False, opt_level="3", debug_assertions=False),
                target=dict(name=name, kind=["lib" if library else "bin"],
                            src_path=str((ROOT / manifest).parent / source)),
                filenames=[str(BIN / "deps/libgpui-fake.rlib")] if library else [],
                executable=None if library else str(BIN / (name + ".exe")))


def replay(events, *, gui=True, finished=True):
    done = dict(reason="build-finished", success=finished)
    data = "\n".join(json.dumps(item) for item in [*events, done]).encode("utf-8")
    return proof.check_artifacts(data, gui=gui)


class Provenance(unittest.TestCase):
    def test_helper_names_are_atomic_and_replay_is_explicit(self):
        old_helper = "runtime/zpaq/obz-zpaq.exe"
        helper = "runtime/zpaq/qzip-zpaq.exe"
        old = {*ARCHIVED_IMAGES, old_helper}
        current = {*IMAGES, helper}
        self.assertEqual(package_images(current), IMAGES)
        self.assertEqual(package_images(old, historical=True), ARCHIVED_IMAGES)
        with self.assertRaises(ValueError):
            package_images(old)
        for names in (current | old, {*IMAGES, old_helper}, {*ARCHIVED_IMAGES, helper},
                      {"qing-zip.exe", "qzip.exe", "obz-worker.exe", helper}):
            with self.subTest(names=names), self.assertRaises(ValueError):
                package_images(names, historical=True)

    def test_cli_stock_and_gui_patched(self):
        cli, gui = build_commands()
        override = gpui.CONFIG.relative_to(ROOT).as_posix()
        self.assertNotIn(override, cli)
        self.assertEqual(gui[gui.index(override)-1], "--config")
        for command in cli, gui:
            self.assertIn("--message-format=json-render-diagnostics", command)
            self.assertIn("--locked", command)
            self.assertIn("native/release.toml", command)
        self.assertEqual(set(replay([fake("qzip-worker"), fake("qzip")], gui=False)),
                         {"qzip", "qzip-worker"})
        with self.assertRaises(ValueError):
            replay([fake("qzip-worker"), fake("qzip"), fake("gpui")], gui=False)

    def test_wrong_crate_path_or_library_rejected(self):
        gui, selected = fake("qing-zip"), fake("gpui")
        self.assertEqual(set(replay([gui, selected])), {"qing-zip", "gpui"})
        for update in (dict(manifest_path="some/other/gpui/Cargo.toml"),
                       dict(filenames=[]), dict(executable="unexpected.exe"),
                       dict(target={**selected["target"], "src_path": "other.rs"}),
                       dict(profile={**selected["profile"], "debug_assertions": True})):
            with self.subTest(update=update), self.assertRaises(ValueError):
                replay([gui, {**selected, **update}])

    def test_missing_or_ambiguous_cargo_artifacts_rejected(self):
        gui, selected = fake("qing-zip"), fake("gpui")
        for events in ([gui], [selected], [gui, selected, selected],
                       [{**gui, "executable": "qing-zip.exe"}, selected]):
            with self.assertRaises(ValueError):
                replay(events)
        with self.assertRaises(ValueError):
            replay([gui, selected], finished=False)
        for first in (False, True, 1, None):
            with self.subTest(first=first), self.assertRaisesRegex(ValueError, "build-finished"):
                replay([gui, selected, dict(reason="build-finished", success=first)])

    def test_no_silent_reuse_on_source_or_output_changes(self):
        contents = {"images": {n: "1"*64 for n in proof.IMAGES}, "gpui": gpui.D3D.sha256,
                    "sources": {"sha256": "2"*64}}
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp).resolve()
            with self.assertRaisesRegex(ValueError, "build receipt"):
                proof.checked_receipt(contents, directory=folder)
            written = proof.checked_receipt(contents, directory=folder, create=True)
            self.assertEqual(proof.checked_receipt(contents, directory=folder), written)
            for key in ("gpui", "sources", *proof.IMAGES):
                other = deepcopy(contents)
                (other if key in contents else other["images"])[key] = "0"*64
                with self.assertRaisesRegex(ValueError, "build receipt"):
                    proof.checked_receipt(other, directory=folder)
            path, = folder.glob("*.json")
            path.write_text("{}", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "build receipt"):
                proof.checked_receipt(contents, directory=folder, create=True)
            self.assertEqual(path.read_text(encoding="utf-8"), "{}")

    def test_changed_snapshot_stops_package(self):
        with patch.object(proof, "identity", return_value={}), \
                patch.object(proof, "checked_receipt", return_value={"new": True}):
            with self.assertRaisesRegex(ValueError, "changed"):
                proof.verify_unchanged({"old": True})

    def test_distributed_license_names_source_and_changes(self):
        notice = gpui.notice()
        for required in (gpui.VERSION, gpui.CRATE_SHA, "LICENSE-APACHE", "qing-zip changed"):
            self.assertIn(required, notice)
        for patch in gpui.PATCHES:
            self.assertEqual(notice.count(patch.path.name), 1)
            self.assertEqual(notice.count(patch.sha256), 1)
            for change in patch.changes:
                for value in (change.file, change.modified, change.original):
                    self.assertIn(value, notice)


if __name__ == "__main__":
    unittest.main()
