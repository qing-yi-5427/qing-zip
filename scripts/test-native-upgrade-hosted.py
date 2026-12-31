"""Pure checks for the native hosted scenario. No process launch or Windows APIs."""
from pathlib import Path, PureWindowsPath
import runpy
from types import SimpleNamespace
import unittest

u = SimpleNamespace(**runpy.run_path(str(Path(__file__).with_name("check-native-upgrade-hosted.py"))))
ROOT = PureWindowsPath("D:/a/_temp/qing-accept-test/app")
PIN = "b" * 64
ENV = {"GITHUB_ACTIONS": "true", "GITHUB_EVENT_NAME": "workflow_dispatch",
       "RUNNER_ENVIRONMENT": "github-hosted", "RUNNER_OS": "Windows",
       "RUNNER_ARCH": "X64", "PROCESSOR_ARCHITECTURE": "AMD64",
       "RUNNER_TEMP": "scratch", "GITHUB_WORKSPACE": "workspace", "ImageOS": "win25",
       "QING_ZIP_DISPOSABLE_UPGRADE": PIN}


class Memory(u.Registry):
    def __init__(self, entries=None):
        self.values = {(*key, False, False): value for key, value in (entries or {}).items()
                       if value is not None}

    def read(self, path, field=None, *, machine=False, view32=False):
        return self.values.get((path, field, machine, view32))


class Routes(unittest.TestCase):
    FILE = u.CLASSES + r"\*\shell\qing-zip-compress-files"
    FOLDER = u.CLASSES + r"\Directory\shell\qing-zip-compress"

    def test_shared_candidates_and_application_handlers_match_legacy_layout(self):
        u.check_catalog()
        self.assertEqual((len(u.EXTENSIONS), len(u.COMMON)), (47, 25))
        reg = Memory(u.routes(ROOT, True))
        self.assertEqual(len(reg.values), 102)
        reg.check_routes(ROOT, True)
        for root in (u.APPLICATION, u.CLASSES + r"\OpenArchive.Archive"):
            self.assertEqual(reg.read(root + r"\shell\open\command", ""),
                             (f'"{ROOT}\\qing-zip.exe" "%1"', 1))
        for ext in u.EXTENSIONS:
            selected = ext in u.COMMON
            self.assertEqual(reg.read(u.APPLICATION + r"\SupportedTypes", ext),
                             ("", 1) if selected else None)
            self.assertEqual(reg.read(u.CAPS + r"\FileAssociations", ext),
                             ("OpenArchive.Archive", 1) if selected else None)
            path = rf"{u.CLASSES}\{ext}\OpenWithProgids"
            self.assertEqual(reg.read(path, "OpenArchive.Archive"), (b"", 0) if selected else None)
            for family in u.PROGIDS[1:]:
                self.assertIsNone(reg.read(path, family))

    def test_each_missing_or_added_route_is_detected_before_and_after_removal(self):
        slots = u.routes(ROOT, True)
        reg = Memory(slots)
        for key, value in slots.items():
            where = (*key, False, False)
            if value is not None:
                del reg.values[where]
            else:
                reg.values[where] = ("unrequested", 1)
            with self.subTest(slot=key), self.assertRaises(ValueError):
                reg.check_routes(ROOT, True)
            if value is not None:
                reg.values[where] = value
                with self.subTest(residue=key), self.assertRaises(ValueError):
                    Memory({key: value}).check_routes(ROOT, False)
            else:
                del reg.values[where]
        reg.check_routes(ROOT, True)

    def test_only_zero_length_reg_none_is_an_open_with_link(self):
        reg = Memory(u.routes(ROOT, True))
        key = (u.CLASSES + r"\.zip\OpenWithProgids", "OpenArchive.Archive", False, False)
        reg.values[key] = (None, 0)
        reg.check_routes(ROOT, True)
        for value in ((b"\0", 0), (b"", 3), ("", 1), None):
            reg.values[key] = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                reg.check_routes(ROOT, True)

    def test_file_and_folder_delegates_must_not_cross_or_change_ownership(self):
        expected = u.routes(ROOT, True)
        for verb, clsid, command in ((self.FILE, u.FILE_ID, "--shell-compress-server"),
                                     (self.FOLDER, u.FOLDER_ID, "--shell-compress-folder-server")):
            server = u.CLASSES + "\\CLSID\\" + clsid
            target = f'"{ROOT}\\qing-zip.exe" {command}'
            self.assertEqual(expected[server + r"\LocalServer32", ""], (target, 1))
            self.assertEqual(expected[verb + r"\command", "DelegateExecute"], (clsid, 1))
            self.assertEqual(expected[verb, "MultiSelectModel"], ("Player", 1))
            for key, value in (
                ((verb, "QingZipExecutable"), (r"C:\Other\qing-zip.exe", 1)),
                ((verb, "MultiSelectModel"), ("Single", 1)),
                ((verb + r"\command", "DelegateExecute"), (u.FILE_ID if verb == self.FOLDER else u.FOLDER_ID, 1)),
                ((server + r"\LocalServer32", ""), (target, 2)),
            ):
                with self.subTest(key=key), self.assertRaises(ValueError):
                    Memory(expected | {key: value}).check_routes(ROOT, True)

    def test_independent_opt_outs_survive_upgrade_without_silently_resetting_preferences(self):
        for selected in (u.COMMON - {".zip", ".7z"}, {".iso"}, set()):
            for files in (True, False):
                for folders in (True, False):
                    for keep in (None, False, True):
                        choices = dict(selected=selected, files=files, folders=folders, keep=keep)
                        reg = Memory(u.routes(ROOT, True, **choices))
                        prefs = {u.KEEP: None if keep is None else (str(int(keep)), 1)}
                        if not selected:
                            prefs[u.OWNER, "OpenWithDisabled"] = ("1", 1)
                            prefs[u.OWNER, "ManagedBy"] = ("OpenArchive.Associations.v1", 1)
                        with self.subTest(**choices):
                            self.assertEqual(reg.read(*u.KEEP), prefs[u.KEEP])
                            for root, enabled in ((self.FILE, files), (self.FOLDER, folders)):
                                self.assertEqual(reg.read(root, "QingZipExecutable") is not None, enabled)
                            self.assertEqual(reg.read(u.OWNER, "OpenWithDisabled"),
                                             None if selected else ("1", 1))
                            self.assertEqual({ext for ext in u.EXTENSIONS
                                              if reg.read(u.APPLICATION + r"\SupportedTypes", ext)}, selected)
                            reg.check_routes(ROOT, True, **choices)
                            Memory(prefs).check_routes(ROOT, False, **choices)
                            for change in (dict(selected=u.COMMON), dict(files=not files),
                                           dict(folders=not folders), dict(keep=not keep)):
                                with self.assertRaises(ValueError):
                                    reg.check_routes(ROOT, True, **(choices | change))

    def test_unrelated_choices_are_not_part_of_the_owned_registration(self):
        extras = {(u.CLASSES + r"\.zip", ""): ("Other.Zip", 1),
                  (u.CLASSES + r"\.zip\OpenWithProgids", "Other.Zip"): (b"", 0)}
        for present in (False, True):
            reg = Memory(u.routes(ROOT, present) | extras)
            before = reg.values.copy()
            reg.check_routes(ROOT, present)
            self.assertEqual(reg.values, before)
            self.assertEqual(reg.defaults()[".zip", ""], ("Other.Zip", 1))


class Policy(unittest.TestCase):
    def test_offline_by_default_even_with_pinned_arguments(self):
        args = u.arguments(["--candidate", "new", "--legacy-dist", "old", "--out", "out", "--sha256", PIN])
        self.assertFalse(args.execute)

    def test_requires_every_host_signal_and_matching_approval(self):
        u.authorization(ENV, PIN)
        for key in ENV:
            with self.subTest(key=key), self.assertRaises(ValueError):
                u.authorization({k: v for k, v in ENV.items() if k != key}, PIN)
        for extra in ({"QING_ZIP_ISOLATED": "1"}, {"RUNNER_ENVIRONMENT": "self-hosted"},
                      {"RUNNER_ARCH": "ARM64"}, {"GITHUB_EVENT_NAME": "push"},
                      {"QING_ZIP_DISPOSABLE_UPGRADE": "a" * 64}):
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                u.authorization(ENV | extra, PIN)

    def test_unknown_owners_abort_in_both_views(self):
        reg = Memory()
        reg.require_fresh()
        roots = (u.ARP, r"Software\qing-zip", r"Software\OpenArchive",
                 *(u.CLASSES + "\\" + name for name in u.HANDLERS))
        for machine in (False, True):
            for view in (False, True):
                for key in [*((k, None) for k in roots), (u.REGISTERED, "qing-zip")]:
                    reg.values = {(*key, machine, view): True}
                    with self.subTest(key=key, view=view, machine=machine), self.assertRaises(ValueError):
                        reg.require_fresh()

    def test_preferences_cannot_be_created_silently(self):
        reg = Memory()
        reg.check_routes(ROOT, False)
        for keep in ("0", "1"):
            reg.values[r"Software\OpenArchive\Extraction", "KeepInitialArchive", False, False] = (keep, 1)
            with self.assertRaises(ValueError):
                reg.check_routes(ROOT, False)

    def test_default_handler_snapshot_covers_registered_formats(self):
        reg = Memory()
        defaults = reg.defaults()
        self.assertIn((".zip", "ProgId"), defaults)
        self.assertIn((".7z", ""), defaults)
        self.assertIn((".tar", "ProgId"), defaults)
        reg.values[u.CLASSES + r"\.rar", "", False, False] = ("unrelated", 1)
        self.assertNotEqual(defaults, reg.defaults())

    def test_receipt_is_ordered_and_typed_including_uninstaller(self):
        files = {"qing-zip.exe": "b" * 64, "Uninstall.exe": "a" * 64}
        old = u.registration(ROOT, u.OLD, files)
        new = u.registration(ROOT, u.NEW, files)
        self.assertEqual((len(old), len(new)), (10, 11))
        self.assertNotIn((u.INSTALL, "NativePackageFiles"), old)
        self.assertEqual(new[u.INSTALL, "NativePackageFiles"],
                         ("a" * 64 + "  Uninstall.exe\n" + "b" * 64 + "  qing-zip.exe\n", 1))
        self.assertEqual(new[u.ARP, "QuietUninstallString"], (f'"{ROOT}\\Uninstall.exe" /S', 1))
        for slot in new:
            with self.subTest(slot=slot), self.assertRaises(ValueError):
                u.check_snapshot(files, files, new | {slot: ("other", 1)}, new)
        with self.assertRaises(ValueError):
            u.check_snapshot(files, files, old | {(u.ARP, "NoModify"): (1, 1)}, old)

    def test_no_adoption_or_residual_legacy_components(self):
        personal = {"个人资料/样本.zip": "untouched"}
        payload = {"Uninstall.exe": "new", "qing-zip.exe": "current"}
        wanted = personal | payload
        u.check_snapshot(wanted, wanted, {}, {})
        for supplied in (wanted | {"qing_zip_app.dll": "obsolete"}, payload, personal,
                         wanted | {"user.txt": "unknown"}, wanted | {"Uninstall.exe": "other"}):
            with self.subTest(supplied=supplied), self.assertRaises(ValueError):
                u.check_snapshot(supplied, wanted, {}, {})
        u.check_snapshot(personal, personal, {}, {})
        with self.assertRaises(ValueError):
            u.check_snapshot(personal, personal, {(u.INSTALL, "InstallDir"): ("other", 1)}, {})

    def test_partial_integrations_are_not_success(self):
        self.assertTrue(u.check_exit(0))
        self.assertFalse(u.check_exit(3))
        for code in (1, 2, 1633, -1):
            with self.assertRaises(ValueError):
                u.check_exit(code)


if __name__ == "__main__":
    unittest.main()
