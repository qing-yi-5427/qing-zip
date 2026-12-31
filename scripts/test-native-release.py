"""Offline tests for package construction. No installation or integration verbs."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from native_build import (BIN, DOCUMENT_TYPES, IMAGES, ROOT, TARGET, audit_images, build_commands,
                          check_hardening, check_build_paths, distribution_env, dependency_graph,
                          document_icons, icon_images, native_version,
                          notice_inventory, numeric_version, sha)
from native_icons import icons_from_group, image_icons
from native_installer import (compile_installer, compiler, deploy_graph, expected_commands,
                              inspect_installer, manifests, reviewed_actions, reviewed_menu_defaults, verify_legacy)
from native_notices import parse_inventory, verify
from native_nsis import EMBEDDED, REVIEWED, check_archive, check_embedded, checked_version, distributions
from native_package import (checksum, engine_sources, manifest, portable_zip, reviewed_layout,
                            stage_extra_notices, stage_guides, verify_extra_notices, verify_notices)
from native_runtime import audit_runtime
from slim_resources import stage_notices_and_zpaq, stage_x64_runtime
from x64_runtime import x64_runtime_files


DRIVER = runpy.run_path(str(ROOT / "scripts/build-native.py"))
OPTIONS = argparse.Namespace(nsis=None, icon=None, source_cache=None, legacy=None, legacy_dist=None)


def placeholder(stage):
    # Text only, even for the files called *.exe. They are never invoked.
    for name in reviewed_layout():
        path = stage / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(("inert file " + name).encode())
    return manifest(stage)


class RebuildEvidence(unittest.TestCase):
    def test_exact_rebuild_checks_images_and_zip_independently(self):
        check = runpy.run_path(str(ROOT / "scripts/rebuild-native-source.py"))["check_identity"]
        match = dict(images_identical=True, changed=[], portable_identical=True,
                     portable_sha256="a" * 64, expected_portable_sha256="a" * 64)
        check(match)
        with self.assertRaisesRegex(ValueError, "executable"):
            check(dict(match, images_identical=False, changed=["qing-zip.exe"]))
        with self.assertRaisesRegex(ValueError, "portable ZIP"):
            check(dict(match, portable_identical=False, portable_sha256="b" * 64))

    def test_image_sections_do_not_replace_file_identity(self):
        facts = runpy.run_path(str(ROOT / "scripts/rebuild-native-source.py"))["image_facts"]
        data = bytearray(256)
        struct.pack_into("<I", data, 60, 64)
        struct.pack_into("<4sHHI", data, 64, b"PE\0\0", 0x8664, 2, 42)
        struct.pack_into("<H", data, 84, 32)
        for index in (0, 1):
            struct.pack_into("<8sIIII", data, 120 + index * 40, b".text", 3,
                             (index + 1) * 4096, 4, 200 + index * 4)
        compare = runpy.run_path(str(ROOT / "scripts/rebuild-native-source.py"))["compare_images"]
        self.assertNotIn("difference", compare(data, bytes(data)))
        changed = data + b"extra"
        changed[205] ^= 1
        changed[249] ^= 1
        self.assertEqual(compare(data, changed)["difference"],
                         dict(common_size=256, differing_bytes=2, affected_4k_blocks=1, unmatched_tail=5))
        first = facts(data)
        self.assertEqual(first["coff_timestamp"], 42)
        self.assertEqual([r["name"] for r in first["sections"]], [".text", ".text"])
        data[-1] = 1
        second = facts(data)
        self.assertNotEqual(first["sha256"], second["sha256"])
        self.assertEqual(first["sections"], second["sections"])
        data[204] = 1
        third = facts(data)
        self.assertEqual(first["sections"][0], third["sections"][0])
        self.assertNotEqual(first["sections"][1]["sha256"], third["sections"][1]["sha256"])
        with self.assertRaisesRegex(ValueError, "Incomplete image section"):
            facts(data[:207])


class Configuration(unittest.TestCase):
    def test_upgrade_rehearsal_requires_pinned_clean_inputs(self):
        script = runpy.run_path(str(ROOT / "scripts/check-native-upgrade.py"))
        read = script["load_candidate"]
        inputs = {name: sha(ROOT / name) for name in script["INPUTS"]}
        build = dict(target=TARGET, dirty=False, start_commit="a" * 40, end_commit="a" * 40,
                     files=dict.fromkeys(reviewed_layout()), inputs=inputs, version="0.20.0")
        with tempfile.TemporaryDirectory(prefix="qing-rehearsal-inputs-") as temp:
            root = Path(temp)
            path = root / "build.json"
            path.write_text(json.dumps(build), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "digest"):
                read(root, "0" * 64, True, {})
            for modification, reason in (
                (dict(dirty=True), "clean"),
                (dict(target="aarch64-pc-windows-msvc"), "x64"),
                (dict(end_commit="b" * 40), "clean"),
                (dict(files={}), "layout"),
                (dict(inputs={}), "Legacy catalog"),
                (dict(inputs={**inputs, "scripts/installer.nsi": "wrong"}), "differ"),
            ):
                path.write_text(json.dumps({**build, **modification}), encoding="utf-8")
                # The flag cannot authorize mismatched inputs for a stable package.
                with self.subTest(reason=reason), self.assertRaisesRegex(ValueError, reason):
                    read(root, sha(path), True, {})

    def test_upgrade_rehearsal_counts_each_mutation_and_preserves_shared_bytes(self):
        script = runpy.run_path(str(ROOT / "scripts/check-native-upgrade.py"))
        receipt = {}
        checks = script["expected_checks"](
            {"old": "1", "app": "2", "same": "3"},
            {"new": "4", "app": "5", "same": "3"}, receipt)
        self.assertEqual(checks["upgrade_faults"], 6)
        self.assertEqual(checks["install_faults"], 14)
        self.assertEqual(checks["remove_faults"], 14)
        for name, expected in {"retired": "old", "added": "new", "replaced": "app",
                               "unchanged": "same"}.items():
            self.assertEqual(receipt[name], [expected])

    def test_release_graph_and_flags(self):
        commands = build_commands()
        self.assertEqual(len(commands), 2)
        self.assertEqual(commands[0][-2:], ["qzip-rs/Cargo.toml", "--bins"])
        self.assertEqual(commands[1][-3:], ["native/Cargo.toml", "--bin", "qing-zip"])
        for command in commands:
            self.assertEqual(command[1:3], ["--config", "native/release.toml"])
            self.assertEqual(command[command.index("--target")+1], TARGET)
            self.assertIn("--locked", command)
            self.assertIn("--release", command)
            self.assertNotIn("shared-app", command)
        self.assertIn("control-flow-guard=yes", check_hardening())
        with patch.object(os, "environ", {**os.environ, "RUSTFLAGS": "unsafe-override"}):
            with self.assertRaisesRegex(ValueError, "override"):
                check_hardening()

    def test_packaged_build_remaps_paths_and_keeps_reviewed_flags(self):
        home = ROOT / "本地 缓存"
        with patch.object(os, "environ", {**os.environ, "CARGO_HOME": str(home)}):
            env = distribution_env()
            flags = env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
            expected = check_hardening()
            self.assertEqual(flags[:len(expected)], expected)
            self.assertIn("--cfg=qing_packaged", flags)
            self.assertLess(flags.index(f"--remap-path-prefix={ROOT}=/qing-zip"),
                            flags.index(f"--remap-path-prefix={home}=/cargo"))
            with patch.object(os, "environ", {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "override"}):
                with self.assertRaisesRegex(ValueError, "override"):
                    distribution_env()

    def test_path_check_covers_utf8_and_wide_strings(self):
        with tempfile.TemporaryDirectory() as tmp:
            image = Path(tmp) / "sample.exe"
            image.write_bytes(b"/cargo/registry/src/lib.rs\x00/qing-zip/src/app.rs")
            check_build_paths(image)
            for codec in ("utf-8", "utf-16-le"):
                for path in (str(ROOT), Path.home().as_posix()):
                    image.write_bytes(b"MZ" + path.encode(codec) + b"\0")
                    with self.assertRaisesRegex(ValueError, "Local build path"):
                        check_build_paths(image)

    def test_active_icon_group_requires_the_exact_png_references(self):
        # NSIS may reverse image IDs. Only the group associates each ID to its size.
        pngs = {ident: b"\x89PNG\r\n\x1a\n" + b"\0" * 8 + struct.pack(">II", n, n)
                for ident, n in ((2, 16), (1, 256))}

        def group(small=2, large=1, size=24):
            return (struct.pack("<HHH", 0, 1, 2)
                    + struct.pack("<BBBBHHIH", 16, 16, 0, 0, 1, 32, size, small)
                    + struct.pack("<BBBBHHIH", 0, 0, 0, 0, 1, 32, 24, large))

        self.assertEqual(icons_from_group(group(), pngs), {16: pngs[2], 256: pngs[1]})
        for broken in (group(1, 2), group(2, 2), group(2, 3), group(size=23), group()[:-1]):
            with self.assertRaisesRegex(ValueError, "icon resources"):
                icons_from_group(broken, pngs)
        with self.assertRaisesRegex(ValueError, "unreferenced"):
            icons_from_group(group(), {**pngs, 3: pngs[1]})

    def test_guide_links_resolve_inside_the_runtime_package(self):
        with tempfile.TemporaryDirectory(prefix="qing-guides-") as temp:
            stage = Path(temp)
            stage_guides(stage, "1.2.3")
            layout = reviewed_layout()
            for filename in ("README.md", "CONTRIBUTING.md"):
                guide = (stage / filename).read_text(encoding="utf-8")
                self.assertIn("1.2.3", guide)
                self.assertNotIn("{{", guide)
                self.assertNotIn("0.19.0-dev", guide)
                for link in re.findall(r"\]\(([^)]+)\)", guide):
                    if not link.startswith(("https://", "#")):
                        self.assertIn(link.split("#")[0], layout, (filename, link))
            for f in stage.rglob("*.md"):
                self.assertNotIn("自动尝试密码本", f.read_text(encoding="utf-8"))

    def test_the_cli_and_desktop_must_share_the_application_version(self):
        def mixed(manifest):
            names = {"native": "qing-zip", "qzip-rs": "qzip-rs",
                     "native-model": "qing-model", "qzip-gui": "qing-desktop"}
            return dict(name=names[manifest.split("/")[0]],
                        version="0.18.0" if manifest.startswith("qzip-rs/") else "0.20.0")
        with patch("native_build.cargo_package", side_effect=mixed):
            with self.assertRaisesRegex(ValueError, "qzip-rs"):
                native_version()

    def test_version_resource(self):
        self.assertEqual(numeric_version("0.20.0"), "0.20.0.0")
        self.assertEqual(numeric_version("0.19.0-dev.1"), "0.19.0.0")
        self.assertEqual(numeric_version("1.2.3+build.4"), "1.2.3.0")
        for value in ("1", "1.2.65536", "1.2.3/path", "1.2.3$BAD", "bad"):
            with self.subTest(value=value), self.assertRaises(ValueError):
                numeric_version(value)

    def test_graph_specific_inventory(self):
        contents = ("Packages\n--------\n"
                    "example 1.0 | MIT\n  Notices: rust/example-1.0/LICENSE\n"
                    "tauri 2.0 | MIT\n  Notices: rust/tauri-2.0/LICENSE\n")
        inventory = notice_inventory(contents, {("example", "1.0")})
        self.assertNotIn(b"tauri", inventory)
        with self.assertRaisesRegex(ValueError, "Missing notices"):
            notice_inventory(contents, {("unknown", "0.0")})

    def test_legacy_loader_rejected_without_launch(self):
        if not OPTIONS.legacy:
            self.skipTest("Supply --legacy with the preserved release directory")
        with self.assertRaisesRegex(ValueError, "legacy shared application loader"):
            audit_images(OPTIONS.legacy.resolve())

    def test_legacy_migration_inventory(self):
        if not OPTIONS.legacy_dist:
            self.skipTest("Supply --legacy-dist for the original Setup and portable ZIP")
        self.assertEqual(verify_legacy(OPTIONS.legacy_dist), 62)

    def test_native_default_compression_guards_partial_owners_without_changing_legacy(self):
        source = (ROOT / "scripts/installer.nsi").read_text("utf-8-sig")
        reviewed_menu_defaults(source)
        for index in range(3, 8):
            for line in (f"ReadRegStr ${index} HKCU", "${AndIf} $" + str(index) + ' == ""'):
                with self.subTest(line=line), self.assertRaises(ValueError):
                    reviewed_menu_defaults(source.replace(line, ""))
        with self.assertRaises(ValueError):
            reviewed_menu_defaults(source.replace('$NativeIntegrationIssues != ""', '$NativeIntegrationIssues == ""'))
        self.assertIn("--install-owned-shortcut", source)
        for old, new in (("--register-compression-menus", "--install-compression-menus"),
                         ("--install-open-with", "--install-native-open-with"),
                         ("--register-quick-menu", "--install-quick-menu"),
                         ("--uninstall-owned-shortcuts", "--uninstall-native-shortcuts")):
            # Read the shared script only. The older branches retain their exact actions.
            self.assertIn(new + "'\n!else\n", source)
            self.assertIn(old + "'\n!endif\n", source)

    def test_native_installer_rejects_unreviewed_integration_and_direct_changes(self):
        commands = list(expected_commands())
        sample = "\n".join([
            "RequestExecutionLevel user", "SetRegView 64", "SetRegView 64",
            commands[0], r'SetOutPath "$PLUGINSDIR"',
            r'WriteUninstaller "$PLUGINSDIR\payload\Uninstall.exe"',
            r'ReadRegStr $NativeOldVersion HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\qing-zip" "DisplayVersion"',
            r'ReadRegStr $NativeOldRoot HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\qing-zip" "InstallLocation"',
            commands[1],
            r'IfFileExists "$INSTDIR\qing-zip.exe" 0 native_missing_directory',
            r'IfFileExists "$INSTDIR\Uninstall.exe" 0 native_missing_directory',
            r'SetOutPath "$INSTDIR"', "IfErrors 0 native_shortcuts_ready",
            "native_missing_directory:", "Abort", "native_shortcuts_ready:",
            r'CreateDirectory "$SMPROGRAMS\qing-zip"',
            r'CreateShortCut "$PLUGINSDIR\start.lnk" "$INSTDIR\qing-zip.exe"', *commands[2:5],
            'StrCmpS $NativeOldVersion "0.18.0" 0 native_quick_upgrade_done',
            'StrCmpS $NativeOldRoot "$INSTDIR" 0 native_quick_upgrade_done',
            commands[5], "Pop $0", "StrCpy $NativeQuickBlocked 1",
            'StrCpy $NativeIntegrationIssues "Menu"', "native_quick_upgrade_done:",
            r'CreateShortCut "$PLUGINSDIR\uninstall.lnk" "$INSTDIR\Uninstall.exe"', commands[6],
            r'CreateShortCut "$PLUGINSDIR\desktop.lnk" "$INSTDIR\qing-zip.exe"', *commands[7:10],
            'StrCmp $NativeQuickBlocked "1" native_quick_option_done', commands[10],
            "native_quick_option_done:",
            "Section -NativeIntegrationReport", 'StrCpy $NativeFinishTitle "Partial"',
            'StrCpy $NativeFinishText "Check integrations"', "SetErrorLevel 3",
            'MessageBox MB_ICONEXCLAMATION "$NativeIntegrationIssues" /SD IDOK', "SectionEnd",
            "Function un.LogIssue", "StrCpy $NativeCleanupIssues 1", "FunctionEnd",
            'Section "Uninstall"', r'SetOutPath "$PLUGINSDIR"', commands[11],
            'StrCmp $R1 "2" native_skip_application', *commands[12:-1],
            "Goto native_remove_files", "native_skip_application:",
            'Push "[optional-cleanup] Skipped"', "Call un.LogIssue", "native_remove_files:",
            commands[-1], 'StrCmp $NativeCleanupIssues "1" 0 native_uninstall_done',
            "SetErrorLevel 3", 'MessageBox MB_ICONEXCLAMATION "Incomplete" /SD IDOK',
            "native_uninstall_done:", "SectionEnd"])
        actions = reviewed_actions(sample)
        # The real preprocessor makes a physical line break inside the string.
        expanded = sample.replace('"$NativeIntegrationIssues"', '"Warning\r\n$NativeIntegrationIssues"')
        self.assertEqual(reviewed_actions(expanded), actions)
        moved = sample.replace('"$NativeIntegrationIssues" /SD IDOK', '"Warning" /SD IDOK\nDetailPrint "$NativeIntegrationIssues"')
        with self.assertRaises(ValueError):
            reviewed_actions(moved)
        self.assertEqual(actions.count("--install-native-shortcut"), 3)
        self.assertEqual(actions.count("--install-native-open-with"), 1)
        self.assertEqual(actions.count("--uninstall-native-shortcuts"), 1)
        self.assertEqual(actions.count("--install-compression-menus"), 1)
        self.assertEqual(actions.count("--install-quick-menu"), 1)
        self.assertEqual(actions.count("--upgrade-native-quick-menu"), 1)
        self.assertEqual(actions.count("--register-open-menu"), 1)
        self.assertEqual(actions.count("--unregister-open-menu"), 1)
        for extra in (r'Delete "$INSTDIR\other.txt"', r'RMDir /r "$INSTDIR"',
                      r'DeleteRegKey HKCU "Software\Classes\*\shell\qing-zip"',
                      r'WriteRegStr HKCU "Software\unknown" "Name" "handle"',
                      r'CopyFiles "$PLUGINSDIR\payload\*" "$INSTDIR"',
                      r'SetOutPath "$PLUGINSDIR\payload\..\unexpected"',
                      r'WriteUninstaller "$INSTDIR\Uninstall.exe"', r'StrCpy $OUTDIR "$PLUGINSDIR"',
                      r'SetOutPath "$INSTDIR"', r'ExecWait "$INSTDIR\qzip.exe shell-enable"'):
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                reviewed_actions(sample + "\n" + extra)
        for old, new in (("--register-open-menu", "shell-enable"),
                         ("--install-native-open-with", "--install-open-with"),
                         ("--install-native-shortcut", "--install-owned-shortcut"),
                         ("--uninstall-native-shortcuts", "--uninstall-owned-shortcuts"),
                         ("--install-compression-menus", "--register-compression-menus"),
                         ("--install-quick-menu", "--register-quick-menu"),
                         ("--upgrade-native-quick-menu", "--install-quick-menu"),
                         ('StrCmp $NativeQuickBlocked "1"', 'StrCmp $NativeQuickBlocked "0"'),
                         ("StrCpy $NativeQuickBlocked 1", "StrCpy $NativeQuickBlocked 0"),
                         ('StrCmpS $NativeOldVersion "0.18.0"', 'StrCmpS $NativeOldVersion "0.19.0"'),
                         ('StrCmpS $NativeOldRoot "$INSTDIR"', 'StrCmpS $NativeOldRoot "$TEMP"'),
                         ('"InstallLocation"', '"WrongLocation"'),
                         ('StrCpy $NativeIntegrationIssues "Menu"', 'DetailPrint "Menu"'),
                         ('Pop $0', 'Pop $NativeOldVersion'),
                         ("SetErrorLevel 3", "SetErrorLevel 0"),
                         ("SetErrorLevel 3", "SetErrorLevel 3\nAbort"),
                         ("$NativeFinishTitle", "$0"),
                         ("$NativeIntegrationIssues", "$0"),
                         ("--unregister-open-menu", "--unregister-open-menu --extra"),
                         ('StrCmp $R1 "2"', 'StrCmp $R1 "3"'),
                         ("StrCpy $NativeCleanupIssues 1", "StrCpy $NativeCleanupIssues 0"),
                         ("Goto native_remove_files", "Goto native_uninstall_done"),
                         ("Call un.LogIssue", ""),
                         ('StrCmp $NativeCleanupIssues "1"', 'StrCmp $NativeCleanupIssues "0"'),
                         ('native_uninstall_done\nSetErrorLevel 3', 'native_uninstall_done\nSetErrorLevel 0'),
                         ('"Incomplete" /SD IDOK', '"Incomplete" /SD IDOK\nAbort'),
                         (r'SetOutPath "$INSTDIR"', r'SetOutPath "$PLUGINSDIR"'),
                         (r'CreateDirectory', 'File "extra.dll"\nCreateDirectory'),
                         (r'CreateDirectory', 'SetOutPath "$PLUGINSDIR"\nCreateDirectory'),
                         (r'CreateShortCut "$PLUGINSDIR\desktop', r'CreateShortCut "$DESKTOP\desktop'),
                         ("RequestExecutionLevel user", "RequestExecutionLevel admin")):
            with self.subTest(new=new), self.assertRaises(ValueError):
                reviewed_actions(sample.replace(old, new))


class Package(unittest.TestCase):
    def setUp(self):
        self.area = tempfile.TemporaryDirectory(prefix="qing-test-native-release-")
        self.addCleanup(self.area.cleanup)
        self.root = Path(self.area.name).resolve()
        self.stage = self.root / "临时 文件"
        self.files = placeholder(self.stage)

    def test_document_icons_are_ordered_and_tied_to_the_executable(self):
        if not OPTIONS.icon:
            self.skipTest("Supply --icon from the current native build")
        source = OPTIONS.icon.resolve(strict=True).parent / "assets/icons"
        root = self.root / "documents"
        icons = root / "assets/icons"
        shutil.copytree(source, icons)
        files = [icons / f"{name}.ico" for name in DOCUMENT_TYPES]
        # Only the inert byte sequence is inspected. No shell action or PE launch.
        table = root / "test-digests.bin"
        table.write_bytes(b"".join(bytes.fromhex(sha(path)) for path in files))
        result = document_icons(root, table)
        self.assertEqual(set(result), {"zip", "7z", "tar", "rar", "archive"})
        self.assertTrue(all(len(group["sizes"]) == 12 for group in result.values()))
        a, b = files[:2]
        original, second = a.read_bytes(), b.read_bytes()
        a.write_bytes(second)
        b.write_bytes(original)
        with self.assertRaises(ValueError):
            document_icons(root, table)
        b.write_bytes(second)
        with self.assertRaises(ValueError):
            document_icons(root, table)
        a.write_bytes(original + b"extra")
        with self.assertRaises(ValueError):
            icon_images(a)
        a.write_bytes(original)
        self.assertEqual(document_icons(root, table), result)
        (icons / "extra.ico").write_bytes(original)
        with self.assertRaises(ValueError):
            document_icons(root, table)

    def test_archive_and_sidecar(self):
        path = self.root / "portable.zip"
        portable_zip(self.stage, path, self.files)
        with zipfile.ZipFile(path) as archive:
            self.assertEqual(archive.namelist(), sorted(self.files))
        self.assertEqual(checksum(path)["sha256"], sha(path))
        self.assertEqual((self.root / "portable.zip.sha256").read_text().split(), [sha(path), path.name])
        with self.assertRaises(FileExistsError):
            portable_zip(self.stage, path, self.files)
        (self.stage / "README.md").write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "differs"):
            portable_zip(self.stage, self.root / "changed.zip", self.files)

    def test_web_or_unreviewed_runtime_rejected(self):
        for name in ("webview2loader.dll", "qing_zip_app.dll", "other.exe", "node.exe",
                     "app.js", "app.css", "app.html", "debug.pdb", "licenses/a.exe",
                     "runtime/7zip/other.dll", "runtime/python/other.py", "notes.txt"):
            with self.subTest(value=name):
                file = self.stage / name
                file.write_bytes(b"not permitted")
                with self.assertRaisesRegex(ValueError, "Unexpected package file"):
                    manifest(self.stage)
                file.unlink()
        (self.stage / "licenses/NSIS-COPYING.txt").unlink()
        with self.assertRaisesRegex(ValueError, "Missing native package"):
            manifest(self.stage)

    def test_installer_and_uninstaller_use_identical_file_lists(self):
        header, receipt = manifests(self.stage, self.files)
        install = header.read_text(encoding="utf-8-sig")
        self.assertNotIn("$INSTDIR", install)
        self.assertIn("$PLUGINSDIR\\payload", install)
        for name in self.files:
            win = name.replace("/", "\\")
            self.assertEqual(install.count(f'File "${{STAGING}}\\{win}"'), 1)
            self.assertEqual(receipt.count(f'{self.files[name]}  {name}\n'), 1)
        self.assertEqual(len(receipt.splitlines()), len(self.files))
        self.assertNotIn(" /r ", install)

    def test_deployment_graph_is_licensed(self):
        packages = dependency_graph(offline=True)
        graph = set(deploy_graph(packages))
        self.assertIn("winreg 0.56.0", graph)
        self.assertTrue(graph <= {" ".join(k) for k in packages})
        with self.assertRaisesRegex(ValueError, "Unreviewed"):
            deploy_graph(packages - {("winreg", "0.56.0")})

    def test_reject_unsafe_names_and_missing_worker(self):
        for name in ("../x", "/absolute", "docs\\a", "dir/" + "$INSTDIR", "a\nb", "name.", "QZIP.EXE"):
            with self.subTest(value=name), self.assertRaises(ValueError):
                manifests(self.stage, {**self.files, name: "unused"})
        del self.files["qzip-worker.exe"]
        with self.assertRaisesRegex(ValueError, "Missing required"):
            manifests(self.stage, self.files)

    def test_no_replacement_of_existing_directory(self):
        with self.assertRaises(FileExistsError):
            DRIVER["fresh_destination"](self.stage)
        with self.assertRaises(ValueError):
            DRIVER["fresh_destination"](ROOT / "runtime/new-output")
        scratch = self.root / ".qing-release-test/payload"
        scratch.mkdir(parents=True)
        (scratch / "ready.txt").write_text("ready")
        final = self.root / "confirmed"
        DRIVER["publish"](scratch, final)
        self.assertEqual((final / "ready.txt").read_text(), "ready")

    def test_setup_payload_round_trip(self):
        if not OPTIONS.nsis or not OPTIONS.icon:
            self.skipTest("Supply --nsis and --icon to test the installer envelope")
        tool, revision = compiler(OPTIONS.nsis)
        icon = OPTIONS.icon.resolve(strict=True)
        self.assertEqual(len(icon_images(icon)), 12)
        setup = self.root / f"qing-zip-{native_version()}-setup.exe"
        guard = compile_installer(tool, self.stage, self.files, icon, native_version(), setup)
        self.assertEqual(guard["nsis_version"], revision)
        self.assertEqual(len(guard["nsis_actions"]), 18)
        self.assertIn("--upgrade-native-quick-menu", guard["nsis_actions"])
        self.assertIn("--register-open-menu", guard["nsis_actions"])
        self.assertIn("--unregister-open-menu", guard["nsis_actions"])
        audit = {}
        extras = inspect_installer(setup, self.files, guard, icon=icon, audit=audit)
        self.assertIn("Uninstall.exe", extras)
        self.assertEqual(image_icons(setup), icon_images(icon))
        self.assertEqual(len(audit["icon_png_sha256"]), 12)
        self.assertEqual(len(audit["bootstrap"]), 5)
        self.assertEqual(audit["bootstrap"]["Setup.exe"]["sha256"], sha(setup))
        self.assertEqual(audit["bootstrap"]["Setup.exe"]["machine"],
                         audit["bootstrap"]["Uninstall.exe"]["machine"])
        with self.assertRaisesRegex(ValueError, "Unexpected deployment helper"):
            inspect_installer(setup, self.files, {"sha256": "different"}, icon=icon)
        with self.assertRaisesRegex(ValueError, "Incomplete NSIS"):
            inspect_installer(setup, {**self.files, "README.md": "wrong digest"}, guard, icon=icon)

    def test_compiler_assets_are_verified_before_running_the_compiler(self):
        if not OPTIONS.nsis:
            self.skipTest("Supply --nsis to check the toolchain")
        tool, version = compiler(OPTIONS.nsis)
        temp = self.root / "compiler"
        for name in REVIEWED:
            destination = temp / name
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(tool.parent / name, destination)
        self.assertEqual(checked_version(temp / "makensis.exe"), version)
        for name in sorted(REVIEWED):
            with self.subTest(name=name):
                changed = temp / name
                changed.write_bytes(b"wrong bytes")
                with patch("native_installer.subprocess.check_output") as launch:
                    with self.assertRaisesRegex(ValueError, "NSIS"):
                        compiler(temp)
                    launch.assert_not_called()
                shutil.copyfile(tool.parent / name, changed)
        with self.assertRaisesRegex(ValueError, "Unrecognized NSIS ZIP"):
            check_archive(self.stage / "README.md")

    def test_bootstrap_resources_must_match_the_reviewed_distribution(self):
        for version, record in distributions().items():
            expected = {name: record["files"][source] for name, source in EMBEDDED.items()}
            check_embedded(expected, version)
            for name in expected:
                with self.subTest(name=name, version=version), self.assertRaisesRegex(ValueError, "resource"):
                    check_embedded({**expected, name: "unexpected"}, version)

    def test_standalone_notices_and_source_index(self):
        if not OPTIONS.nsis:
            self.skipTest("Supply --nsis to check bootstrap notices")
        tool, version = compiler(OPTIONS.nsis)
        stage = self.root / "other-notices"
        inventory = notice_inventory((ROOT / "licenses/THIRD-PARTY-NOTICES.txt").read_text("utf-8"),
                                     dependency_graph(offline=True))
        self.assertNotIn(b"The ARM64 runtime", inventory)
        stage_x64_runtime(ROOT / "runtime", stage, x64_runtime_files(ROOT))
        stage_notices_and_zpaq(ROOT, stage, notice_inventory=inventory)
        stage_extra_notices(stage, tool, version)
        verified = verify_extra_notices(stage, inventory, version)
        self.assertEqual(len(verified), 14)
        for name in [*verified, "licenses/THIRD-PARTY-NOTICES.txt"]:
            file = stage / name
            original = file.read_bytes()
            file.write_bytes(original + b"unreviewed")
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "third-party notice"):
                verify_extra_notices(stage, inventory, version)
            file.write_bytes(original)

    def test_staged_runtime_and_rust_sources(self):
        stage = self.root / "notices"
        packages = dependency_graph(offline=True)
        inventory = verify(packages)
        self.assertEqual(set(parse_inventory(inventory.decode())[1]), packages)
        stage_x64_runtime(ROOT / "runtime", stage, x64_runtime_files(ROOT))
        stage_notices_and_zpaq(ROOT, stage, notice_inventory=inventory)
        bundle = stage / "licenses/rust-notices.zip"
        self.assertGreater(verify_notices(bundle, inventory), 0)
        self.assertTrue((stage / "runtime/zpaq/sources.zip").is_file())
        self.assertFalse((stage / "runtime/zpaq/libzpaq.cpp").exists())
        self.assertTrue((stage / "runtime/python/ace_worker.py").is_file())
        with zipfile.ZipFile(bundle, "a") as archive:
            archive.writestr("unreviewed", b"ignored?")
        with self.assertRaisesRegex(ValueError, "Unexpected Rust license archive"):
            verify_notices(bundle, inventory)
        sums = stage / "licenses/native-rust-files.sha256"
        sums.write_bytes(b"0" * 64 + sums.read_bytes()[64:])
        with self.assertRaisesRegex(ValueError, "Changed staged checksum"):
            verify_notices(bundle, inventory)

    def test_runtime_pe_layout_is_pinned_to_source_and_reviewed_architectures(self):
        stage = self.root / "runtime-check"
        stage_x64_runtime(ROOT / "runtime", stage, x64_runtime_files(ROOT))
        stage_notices_and_zpaq(ROOT, stage)
        result = audit_runtime(stage)
        self.assertEqual(result["versions"]["nanazip"], "7.0.1882.0")
        self.assertEqual(result["versions"]["7zip"], "26.06")
        images = result["images"]
        self.assertEqual([n for n, i in images.items() if i["machine"] != "0x8664"], ["7zip/7z.sfx"])
        self.assertEqual(images["7zip/7z.sfx"]["machine"], "0x014c")
        self.assertIn("k7base.dll", images["nanazip/NanaZip.Core.dll"]["adjacent"])
        with (stage / "runtime/nanazip/K7Base.dll").open("ab") as file:
            file.write(b"changed")
        with self.assertRaisesRegex(ValueError, "Runtime changed"):
            audit_runtime(stage)

    def test_engine_sources(self):
        if not OPTIONS.source_cache:
            self.skipTest("Supply --source-cache for an offline engine-source bundle")
        first = engine_sources(self.root, OPTIONS.source_cache, True, native_version())
        with zipfile.ZipFile(first) as archive:
            self.assertIn("nanazip-modified/zip-aes-acp.patch", archive.namelist())
            self.assertIn("lzma-rust2-modified-0.23.0/src/lib.rs", archive.namelist())
        second = engine_sources(self.root / "second", OPTIONS.source_cache, True, native_version())
        self.assertEqual(sha(first), sha(second))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, add_help=False)
    for key in ("--nsis", "--icon", "--source-cache", "--legacy", "--legacy-dist"):
        parser.add_argument(key, type=Path)
    OPTIONS, rest = parser.parse_known_args()
    unittest.main(argv=[sys.argv[0], *rest])
