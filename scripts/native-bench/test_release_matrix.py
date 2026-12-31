"""No app launch, registry, Explorer or clipboard access."""
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import release_matrix as matrix
from release_report import labels


class MatrixTests(unittest.TestCase):
    def test_reviewed_exact_plan(self):
        groups = matrix.ordinary()
        cases = matrix.cases_for(groups, list(groups))
        self.assertEqual((len(cases), sum(map(len, cases.values()))), (160, 612))
        self.assertFalse(cases.keys() - labels().keys())
        self.assertEqual(cases["workbench_intake_limits"], ["limits", "recent"])
        self.assertEqual(cases["preview"][-1], "password")
        self.assertIn("offset", cases["workbench_properties"])
        self.assertEqual(cases["preview_integrity"],
                         ["store", "deflate", "descriptor", "eviction", "restore_changed", "vault_refill"])
        self.assertEqual(matrix.PRIVATE_TEXT & cases.keys(), matrix.PRIVATE_TEXT)
        self.assertNotIn("workbench_windows", cases)

    def test_reviewed_additions_in_driver_order(self):
        groups = matrix.ordinary()
        cases = matrix.cases_for(groups, list(groups))
        for suite, names in {
            "window_restore": "placement",
            "frame_wake": "maximize duplicate keyboard",
            "inner_repair": "recover retry closed",
            "filter_keys": "escape",
            "tool_submit": "checksum switch",
            "deep_companion": "companion history",
            "readonly_edit": "numbered split",
            "runtime_status": "template fallback",
            "encoding_keys": "single alternating",
            "member_suffix": "plain explicit automatic",
            "tool_descriptions": "recovery checksum formats shell",
            "deep_identity": "extensionless same_leaf root_skip",
            "parent_refresh": "comment rename_member",
            "recent_changed": "changed",
            "sync_protection": "protection",
            "legacy_creation": "basic_store basic_max archive_default shell_first workspace_first",
            "shared_add": "review_cancel direct_toggle",
            "limits_draft": "cancel once success ordinary settings",
            "properties_sessions": "solid_split partial_header layers cancel_switch",
            "create": "interrupted remaining_one",
            "edit_menu": "rename digests protected",
            "profile_failure": "corrupt future valid",
            "selection_burst": "details tiles header toolbar totals",
            "column_tabs": "tabs",
            "encoding_edit": "utf8 gbk big5 korean japanese oem cyrillic big5_rename_guard big5_delete_guard",
            "row_info": "files",
            "preview_tabs": "tabs",
            "tab_close_focus": "selected pristine menu",
            "tab_identity": "single double nested",
            "tab_views": "layout relative",
            "search_ready": "click keyboard committed",
            "projection": "large incomplete scopes pending wrapped",
            "parallel": "overlap cancel_one retained retarget close_busy exit_retained exit_return same_name",
            "created": ("iso lzh zip 7z tgz tzst wim zipx zip_split 7z_split tar_split "
                        "zip_folder 7z_folder zip_unchecked iso_unchecked zip_single_volume"),
            "created_large": "zip 7z",
            "compact_sizes": "light dark",
            "conflict_copy": "skip rename",
            "interrupted_edit": "replaced held destination",
            "vault_labels": "labels",
            "tool_focus": "digest volumes empty current",
            "editor_prefs": "readonly shared",
            "nested_focus": "direct switched selected",
            "open_queue": "auto tab row checkbox",
            "nested_reopen": "unchanged changed",
            "nested_busy": "busy",
            "sync_review": "source_swap archive_swap change_sources change_mode stale_preview",
            "writeback_scope": "family editor",
            "retained_versions": "versions",
            "reopen_password": "outer inner",
            "busy_exit": "batch_busy deep_cancel",
            "deep_exit": "quick_resume quick_exit main_resume main_exit",
            "deep_root_limit": "root_limit volume_family occupied",
            "extract_checks": "compound_single compound_wrapped compound_mixed blocked_parent blocked_directory task_focus",
            "retry_decoding": "retry_decoding",
            "verification_cancel": "cancel_selected",
            "volume_resupply": "supply_7z open_later open_gap",
            "created_select": "selected",
            "output_inside": "inside",
            "tree_order": "ascii chinese",
            "time_storage": "zip_default zip_all zip_only_modified zip_none 7z_default 7z_all 7z_only_modified 7z_none sfx_default sfx_all sfx_only_modified sfx_none",
            "deep_tail": "tail",
            "deep_attention": "search",
            "maintenance_more": "deletion_pages mixed_zipx",
            "overlap_properties": "overlap",
            "repair_offer": "occupied crc",
            "menu_back": "view_left selection_escape tab_exit view_escape root_left checks toolbar_escape",
            "menu_pointer": "view_mouse selection_mouse",
            "folder_queue": "resume skip abandon cancel_running",
            "copy_outputs": "first last split missing rewritten unchecked",
            "settings_focus": "light dark toolbox reading",
            "format_controls": "archives tar streams raw other method_rules word_format word_valid preset_iso empty_password write_tgz write_zipx legacy_iso",
            "repack": "background cancel",
            "batch_outcomes": "details",
            "deep_records": "records",
            "comment_encoding": "utf8_auto utf8_with_gbk gbk_with_gbk limit",
            "repair_cancel": "descriptor_256m",
            "editor_writeback": "direct conflict known",
            "local_creation": "address create address_history",
            "extract_spelling": "fullwidth wrapped",
            "preview_extract": "nested custom image mixed",
            "preview_password": "navigation",
            "add_encryption": "replace_plain update fresh sync",
            "verification_tabs": "unrelated",
            "repair_encoding": "history new_source changed",
            "deep_scope": "selection folder all",
            "setting_during_extract": "overwrite smart",
            "tool_return": "catalog isolated_help",
        }.items():
            self.assertEqual(cases["workbench_" + suite], names.split(), suite)

    def test_plan_digest_is_independent_of_checkout_newlines(self):
        source = (matrix.HERE / "ordinary_cases.toml").read_text(encoding="utf-8")
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "cases.toml"
            for newline in ("\n", "\r\n"):
                path.write_bytes(source.replace("\n", newline).encode())
                self.assertEqual(matrix.ordinary(path), matrix.ordinary())

    def test_unreviewed_plan(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "cases.toml"
            path.write_text('[test]\nworkbench = "create"\n', encoding="utf-8")
            with self.assertRaises(ValueError):
                matrix.ordinary(path)

    def test_no_invalid_paths_repeats_or_extra_cases(self):
        for fields in ({"../other": "a"}, {"workbench_windows": "x"},
                       {"browser": "partial"}, {"browser": "ok ok"},
                       {"preview": ""}, {"browser": "--out"}):
            with self.assertRaises(ValueError):
                matrix.cases_for({"group": fields}, ["group"])
        for name in ("", ".", "con", "other/a", "my-x/../b", "c:/elsewhere", "d-x:side"):
            with self.assertRaises(ValueError):
                matrix.target(name)
        for groups in [[], ["bad"], ["core", "core"]]:
            with self.assertRaises(ValueError):
                matrix.cases_for(matrix.ordinary(), groups)

    def test_private_text_is_explicit(self):
        self.assertEqual(matrix.PRIVATE_TEXT, {"workbench_hash_copy", "workbench_preview_selection",
                                               "workbench_archive_paths", "workbench_edit_menu",
                                               "workbench_conflict_copy", "workbench_copy_outputs"})
        pin = "a" * 64
        with patch.dict(matrix.os.environ, {matrix.GATE: pin, "QING_ZIP_ISOLATED": "0"}):
            env = matrix.child_env(Path("x"), None)
            self.assertNotIn(matrix.GATE, env)
            self.assertEqual(env["QING_ZIP_ISOLATED"], "1")
            self.assertEqual(matrix.child_env(Path("y"), pin)[matrix.GATE], pin)
            with patch("release_matrix.subprocess.run") as run:
                for driver in matrix.PRIVATE_TEXT:
                    plan = dict(gui_sha256=pin, suites={driver: ["fixture"]})
                    for given in (None, "", "b" * 64, pin.upper(), pin + "\n"):
                        with self.assertRaises(ValueError):
                            matrix.execute(None, None, plan, given)
                    for bad in (None, "", "g" * 64, pin[:-1], pin.upper(), pin + "\n"):
                        with self.assertRaises(ValueError):
                            matrix.execute(None, None, dict(plan, gui_sha256=bad), bad)
                run.assert_not_called()

    def test_private_text_is_limited_to_reviewed_suites(self):
        with tempfile.TemporaryDirectory() as root, patch("release_matrix.subprocess.run") as run, \
                patch("release_matrix.inspect", return_value={}):
            base = Path(root).resolve()
            exe = base / "dummy"
            exe.write_bytes(b"fixture")
            pin = matrix.digest(exe)
            groups = matrix.ordinary()
            suites = {k: v for k, v in matrix.cases_for(groups, list(groups)).items()
                      if k in matrix.PRIVATE_TEXT or k in ("workbench", "browser", "preview_integrity",
                                                            "workbench_vault_labels", "workbench_editor_prefs")}
            run.return_value = subprocess.CompletedProcess([], 0)
            with patch.dict(matrix.os.environ, {matrix.GATE: "inherited"}):
                matrix.execute(base / "run", exe, dict(gui_sha256=pin, suites=suites), pin)
            self.assertEqual(run.call_count, len(suites))
            for suite, call in zip(suites, run.call_args_list):
                env = call.kwargs["env"]
                self.assertEqual(env["QING_ZIP_ISOLATED"], "1")
                self.assertEqual(env.get(matrix.GATE), pin if suite in matrix.PRIVATE_TEXT else None)

    def test_failure_and_input_immutability(self):
        with tempfile.TemporaryDirectory() as root, patch("release_matrix.subprocess.run") as run:
            base = Path(root).resolve()
            exe = base / "dummy"
            exe.write_bytes(b"fixture")
            out = base / "new-run"
            suites = {"workbench": ["create"], "browser": ["tabs"]}
            plan = dict(gui_sha256=matrix.digest(exe), suites=suites)
            run.return_value = subprocess.CompletedProcess([], 1)
            with self.assertRaisesRegex(ValueError, "Failures retained"):
                matrix.execute(out, exe, plan, None)
            self.assertEqual(run.call_count, 2)
            for call, (name, expected) in zip(run.call_args_list, suites.items()):
                command, = call.args
                self.assertEqual(command[-2:], ["--cases", *expected])
                self.assertIn(str(matrix.HERE / (name + ".py")), command)
                for key in ("TEMP", "TMP", "TMPDIR"):
                    self.assertEqual(Path(call.kwargs["env"][key]), out / "scratch")
                self.assertNotIn(matrix.GATE, call.kwargs["env"])
            with self.assertRaisesRegex(ValueError, "Incomplete run"):
                matrix.verify(out, plan)
            with self.assertRaises(FileExistsError):
                matrix.execute(out, exe, plan, None)
            self.assertEqual(run.call_count, 2)


if __name__ == "__main__":
    unittest.main()
