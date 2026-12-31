"""Validate the pinned GPUI source offline. No native window or registry calls."""
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import native_gpui as gpui


class Source(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.bundle = Path(temp.name).resolve() / "test-gpui"

    def test_release_cache_key_is_short_and_ordered(self):
        prior = gpui.DROP_RESULT_WINDOWS
        self.assertEqual(gpui.bundle_for(prior).name, "qing-gpui-" +
                         "-".join(p.sha256[:12] for p in prior))
        self.assertLessEqual(len(gpui.BUNDLE.name), 42)
        self.assertNotEqual(gpui.BUNDLE, gpui.bundle_for(gpui.PATCHES[::-1]))
        self.assertNotEqual(gpui.BUNDLE, gpui.bundle_for(gpui.PATCHES + prior))
        self.assertLessEqual(len(gpui.bundle_for(gpui.PATCHES + prior).name), 42)

    def test_prepare_and_reuse(self):
        original = gpui.upstream(gpui.locked_archive())
        receipt = gpui.prepare(self.bundle)
        location = self.bundle / gpui.NAME
        modified = [item for item, data in original.items() if data != (location / item).read_bytes()]
        expected = {change.file for item in gpui.PATCHES for change in item.changes}
        self.assertEqual(set(modified), expected)
        self.assertEqual(expected, {"src/platform/windows/directx_devices.rs", "src/window.rs",
                                    "src/platform/windows/window.rs", "src/text_system/line_layout.rs",
                                    "src/platform/windows/direct_write.rs", "src/platform.rs",
                                    "src/platform/windows/directx_renderer.rs",
                                    "src/platform/test/window.rs", "src/platform/mac/window.rs",
                                    "src/platform/linux/x11/window.rs", "src/platform/linux/wayland/window.rs",
                                    "src/platform/windows/platform.rs", "src/platform/windows/events.rs"})
        self.assertEqual(receipt["patches"], [gpui.patch_metadata(p) for p in gpui.PATCHES])
        self.assertEqual(receipt["files"], 183)
        for filename in expected:
            self.assertIn("qing-zip modification", (location / filename).read_text("utf-8"))
        self.assertEqual(receipt["license_sha256"], gpui.sha(original["LICENSE-APACHE"]))
        with patch.object(gpui.subprocess, "run", side_effect=AssertionError("unexpected Git call")):
            self.assertEqual(gpui.prepare(self.bundle), receipt)

    def test_missing_families_still_force_refresh(self):
        gpui.prepare(self.bundle)
        file = gpui.DIRECTWRITE.changes[0].file
        text = (self.bundle / gpui.NAME / file).read_text("utf-8")
        upstream = gpui.upstream(gpui.locked_archive())[file].decode("utf-8")
        marker = "    unsafe fn update_system_font_collection"
        self.assertIn(marker, text)
        initial, retry = text.split(marker)
        # Recovery moved the GPU replacement method out of DirectWriteState.
        # Compare every font method and all other code following that impl.
        end = "\n}\n\nimpl Drop for DirectWriteState"
        methods, tail = retry.split(end)
        original, original_tail = upstream.split(marker)[1].split(end)
        self.assertEqual(methods, original.split("\n\n    fn handle_gpu_lost(")[0])
        self.assertEqual(tail, original_tail)
        self.assertIn("self.update_system_font_collection()", retry)
        self.assertIn("GetSystemFontCollection(false, &mut collection, true)", retry)
        self.assertLess(initial.index("GetSystemFontCollection(false, &mut result, false)"),
                        initial.index("GetSystemFontCollection(false, &mut result, true)"))

    def test_modified_patch_or_crate(self):
        unknown = self.bundle.parent / "unknown"
        unknown.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "archive hash"):
            gpui.upstream(unknown)
        for p in gpui.PATCHES:
            with patch.object(gpui.Patch, "path", unknown), self.assertRaisesRegex(ValueError, "patch"):
                gpui.prepare(self.bundle, patches=(p,))
        self.assertFalse(self.bundle.exists())

    def test_isolate_individual_patches(self):
        directories = set()
        for item in gpui.PATCHES:
            chain = {
                gpui.IDLE: (gpui.DROP, gpui.DIRECTWRITE, gpui.FRAMES, gpui.RESTORE,
                            gpui.RECOVERY, gpui.DROP_RESULT, gpui.TITLEBAR),
                gpui.FRAMES: (gpui.DROP,),
                gpui.RESTORE: (gpui.DROP, gpui.FRAMES),
                gpui.RECOVERY: (gpui.DROP, gpui.DIRECTWRITE, gpui.FRAMES, gpui.RESTORE),
                gpui.DROP_RESULT: (gpui.DROP, gpui.DIRECTWRITE, gpui.FRAMES,
                                   gpui.RESTORE, gpui.RECOVERY),
                gpui.TITLEBAR: (gpui.DROP, gpui.DIRECTWRITE, gpui.FRAMES,
                                gpui.RESTORE, gpui.RECOVERY, gpui.DROP_RESULT),
            }
            patches = (*chain.get(item, ()), item)
            folder = self.bundle.parent / gpui.bundle_for(patches).name
            self.assertNotEqual(folder.name, gpui.BUNDLE.name)
            self.assertNotIn(folder.name, directories)
            directories.add(folder.name)
            proof = gpui.prepare(folder, patches=patches)
            self.assertEqual(proof["patches"], [gpui.patch_metadata(p) for p in patches])
            with self.assertRaisesRegex(ValueError, "different or extra source"):
                gpui.verify(folder)
        with self.assertRaisesRegex(ValueError, "overlapping"):
            gpui.verified_patches((gpui.D3D, gpui.D3D))
        with self.assertRaisesRegex(ValueError, "no reviewed"):
            gpui.verified_patches(())

    def test_overlapping_patches_require_exact_predecessors(self):
        for patches in ((gpui.FRAMES,), (gpui.FRAMES, gpui.DROP),
                        (gpui.RESTORE,), (gpui.DROP, gpui.RESTORE, gpui.FRAMES),
                        (gpui.RECOVERY,), (*gpui.FRAME_WINDOWS, gpui.RECOVERY),
                        (gpui.DROP, gpui.FRAMES, gpui.RESTORE, gpui.RECOVERY),
                        (gpui.DROP_RESULT,), (*gpui.RESTORE_WINDOWS, gpui.DROP_RESULT),
                        (gpui.IDLE,), (*gpui.DROP_RESULT_WINDOWS, gpui.IDLE),
                        (gpui.TITLEBAR,), (*gpui.RECOVERY_WINDOWS, gpui.TITLEBAR),
                        (*gpui.PATCHES, gpui.TITLEBAR), (*gpui.PATCHES, gpui.DROP_RESULT),
                        (*gpui.PATCHES, gpui.RECOVERY), (*gpui.PATCHES, gpui.RESTORE),
                        (*gpui.PATCHES, gpui.FRAMES), (*gpui.PATCHES, gpui.DROP)):
            with self.subTest(patches=[p.name for p in patches]), self.assertRaises(ValueError):
                gpui.prepare(self.bundle, patches=patches)
            self.assertFalse(self.bundle.exists())
        previous = gpui.prepare(self.bundle, patches=gpui.DIRECTWRITE_WINDOWS)
        with self.assertRaisesRegex(ValueError, "different or extra source"):
            gpui.verify(self.bundle)
        self.assertEqual(previous, gpui.verify(self.bundle, patches=gpui.DIRECTWRITE_WINDOWS))

    def test_six_layer_receipt_and_recovery_notice(self):
        old = gpui.prepare(self.bundle, patches=gpui.RESTORE_WINDOWS)
        self.assertEqual(old, gpui.verify(self.bundle, patches=gpui.RESTORE_WINDOWS))
        self.assertIn(gpui.RESTORE_WINDOWS, gpui.RELEASE_SETS)
        self.assertIn(gpui.RECOVERY_WINDOWS, gpui.RELEASE_SETS)
        with self.assertRaisesRegex(ValueError, "different or extra source"):
            gpui.verify(self.bundle)
        notice = gpui.notice().split(gpui.RECOVERY.description)[1]
        self.assertIn(gpui.RECOVERY.sha256, notice)
        for change in gpui.RECOVERY.changes:
            self.assertIn(change.file, notice)
            self.assertIn(change.original, notice)
            self.assertIn(change.modified, notice)

    def test_drop_effect_requires_the_reviewed_recovery_window(self):
        old = gpui.prepare(self.bundle, patches=gpui.RECOVERY_WINDOWS)
        self.assertEqual(old, gpui.verify(self.bundle, patches=gpui.RECOVERY_WINDOWS))
        with self.assertRaisesRegex(ValueError, "different or extra source"):
            gpui.verify(self.bundle)
        notice = gpui.notice().split(gpui.DROP_RESULT.description)[1]
        self.assertIn(gpui.DROP_RESULT.sha256, notice)
        for change in gpui.DROP_RESULT.changes:
            self.assertIn(change.file, notice)
            self.assertIn(change.original, notice)
            self.assertIn(change.modified, notice)

    def test_caption_hit_testing_preserves_the_eight_layer_release(self):
        previous = gpui.prepare(self.bundle, patches=gpui.DROP_RESULT_WINDOWS)
        self.assertEqual(previous, gpui.verify(self.bundle, patches=gpui.DROP_RESULT_WINDOWS))
        self.assertIn(gpui.DROP_RESULT_WINDOWS, gpui.RELEASE_SETS)
        with self.assertRaisesRegex(ValueError, "different or extra source"):
            gpui.verify(self.bundle)
        notice = gpui.notice().split(gpui.TITLEBAR.description)[1]
        self.assertIn(gpui.TITLEBAR.sha256, notice)
        for change in gpui.TITLEBAR.changes:
            self.assertIn(change.file, notice)
            self.assertIn(change.original, notice)
            self.assertIn(change.modified, notice)

    def test_idle_change_preserves_previous_caption_build(self):
        previous = gpui.prepare(self.bundle, patches=gpui.TITLEBAR_WINDOWS)
        self.assertEqual(previous, gpui.verify(self.bundle, patches=gpui.TITLEBAR_WINDOWS))
        self.assertIn(gpui.TITLEBAR_WINDOWS, gpui.RELEASE_SETS)
        with self.assertRaisesRegex(ValueError, "different or extra source"):
            gpui.verify(self.bundle)
        notice = gpui.notice().split(gpui.IDLE.description)[1]
        self.assertIn(gpui.IDLE.sha256, notice)
        for change in gpui.IDLE.changes:
            self.assertIn(change.file, notice)
            self.assertIn(change.original, notice)
            self.assertIn(change.modified, notice)

    def test_corrupted_intermediate_file_stops_before_next_patch(self):
        run = gpui.subprocess.run
        calls = []

        def apply_patch(*args, **kwargs):
            result = run(*args, **kwargs)
            calls.append(gpui.sha(kwargs["input"]))
            if calls[-1] == gpui.DROP.sha256:
                (kwargs["cwd"] / "src/window.rs").write_bytes(b"changed")
            return result

        with patch.object(gpui.subprocess, "run", side_effect=apply_patch):
            with self.assertRaisesRegex(ValueError, "wrong result after drop patch"):
                gpui.prepare(self.bundle, patches=(gpui.DROP, gpui.FRAMES))
        self.assertEqual(calls, [gpui.DROP.sha256])
        self.assertFalse(self.bundle.exists())

    def test_mutated_cache_stays_untouched(self):
        gpui.prepare(self.bundle)
        source = self.bundle / gpui.NAME
        for path in (source / "build.rs", source / "extra", self.bundle / gpui.CONFIG.name,
                     *(source / item.file for p in gpui.PATCHES for item in p.changes)):
            with self.subTest(path=path):
                original = path.read_bytes() if path.exists() else None
                path.write_bytes(b"unexpected")
                with self.assertRaises(ValueError):
                    gpui.prepare(self.bundle)
                self.assertEqual(path.read_bytes(), b"unexpected")
                if original is None:
                    path.unlink()
                else:
                    path.write_bytes(original)
        (source / "LICENSE-APACHE").unlink()
        with self.assertRaisesRegex(ValueError, "missing"):
            gpui.verify(self.bundle)

    def test_graph_requires_exact_source_and_features(self):
        original = f"1#gpui v{gpui.VERSION} <features=>\n2#child v1.0.0 <features=win>\n"
        patched = original.replace(" <features=>", f" ({gpui.SOURCE}) <features=>")
        gpui.check_graph(original, patched)
        for other in (original, patched.replace("win", "other"), patched.replace("2#", "1#")):
            with self.assertRaisesRegex(ValueError, "Cargo tree"):
                gpui.check_graph(original, other)

    def test_isolated_config_has_no_unrelated_options(self):
        before = os.environ.get("CARGO_HOME")
        gpui.prepare(self.bundle)
        file = self.bundle / gpui.CONFIG.name
        config = gpui.tomllib.loads(file.read_text("utf-8"))
        self.assertEqual(config, {"paths": [f"{self.bundle.name}/{gpui.NAME}"]})
        self.assertEqual(file.parent.parent / config["paths"][0], self.bundle / gpui.NAME)
        self.assertEqual(before, os.environ.get("CARGO_HOME"))


if __name__ == "__main__":
    unittest.main()
