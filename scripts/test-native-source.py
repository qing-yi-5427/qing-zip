"""Offline source-export checks using in-memory Git entries and private scratch files."""
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import native_source as source


REVISION = "1" * 40
NAME = "qing-zip-0.20.0"
PREFIX = NAME + "/"
FILES = {"LICENSE": b"test\n", "docs/notes.txt": b"ordinary file\n", "empty": b""}


def git_list():
    result = bytearray()
    for path, body in FILES.items():
        oid = hashlib.sha1(b"blob %d\0" % len(body) + body, usedforsecurity=False).hexdigest()
        result.extend(f"100644 blob {oid}  {len(body)}\t{path}\0".encode())
    return bytes(result)


def zip_to(out, files, revision=REVISION):
    with zipfile.ZipFile(out, "w") as z:
        z.comment = revision.encode()
        z.writestr(PREFIX, b"")
        z.writestr(PREFIX + "docs/", b"")
        for name, body in files.items():
            z.writestr(PREFIX + name, body)


class SourceExport(unittest.TestCase):
    def setUp(self):
        area = tempfile.TemporaryDirectory()
        self.addCleanup(area.cleanup)
        self.folder = Path(area.name)
        self.archive = self.folder / (NAME + "-source.zip")
        self.checksum = self.archive.with_suffix(".zip.sha256")
        self.build = self.folder / "build.json"
        self.record = dict(start_commit=REVISION, end_commit=REVISION, version="0.20.0",
                           target=source.TARGET, dirty=False, inputs={
                               "LICENSE": hashlib.sha256(FILES["LICENSE"]).hexdigest()})
        self.build.write_bytes(json.dumps(self.record).encode())
        self.pin = source.sha(self.build)
        self.listing = patch.object(subprocess, "check_output", return_value=git_list())
        self.query = self.listing.start()
        self.addCleanup(self.listing.stop)

    def export(self, expected=None):
        return source.package(self.build, self.pin, self.folder, expected=expected)

    def test_create_then_read_only(self):
        def archive(command, *, cwd, stdout, check):
            self.assertEqual(command[-4:], ["archive", "--format=zip", "--prefix=" + PREFIX, REVISION])
            self.assertTrue(check)
            self.assertEqual(cwd, source.ROOT)
            zip_to(stdout, FILES)
        with patch.object(subprocess, "run", side_effect=archive) as create:
            report = self.export()
            self.assertEqual(report["files"], 3)
            self.assertEqual(report["bytes"], sum(map(len, FILES.values())))
            self.assertEqual(self.export(report["sha256"]), report)
            with self.assertRaisesRegex(ValueError, "fresh"):
                self.export()
            create.assert_called_once()
        self.assertEqual(self.query.call_args.args[0][-3:], ["ls-tree", "-rzl", REVISION])
        self.assertEqual(source.sha(self.archive), report["sha256"])

    def test_refuse_stale_or_untrusted_build(self):
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            source.release(self.build, "2" * 64)
        for fields in ({"dirty": True}, {"version": "../0.20"}, {"target": "foreign"},
                       {"end_commit": "2" * 40}, {"start_commit": "--help", "end_commit": "--help"}):
            self.build.write_bytes(json.dumps({**self.record, **fields}).encode())
            with self.subTest(fields=fields), self.assertRaisesRegex(ValueError, "clean"):
                source.release(self.build, source.sha(self.build))
        self.query.assert_not_called()

    def test_wrong_revision_contents_or_members(self):
        for revision, files, error in (
                ("2" * 40, FILES, "commit"),
                (REVISION, {**FILES, "LICENSE": b"xxxx\n"}, "Git object"),
                (REVISION, {**FILES, "docs/notes.txt": b"short"}, "Unexpected"),
                (REVISION, {**FILES, "license": b"shadow"}, "Duplicate"),
                (REVISION, {**FILES, "Spare": b"x"}, "Unexpected"),
                (REVISION, {"LICENSE": FILES["LICENSE"]}, "missing")):
            zip_to(self.archive, files, revision)
            with self.subTest(error=error), self.assertRaisesRegex(ValueError, error):
                source.verify_archive(self.archive, self.record)

    def test_build_inputs_and_file_modes(self):
        zip_to(self.archive, FILES)
        for inputs in ({"LICENSE": "0" * 64}, {"missing": "0" * 64}):
            with self.subTest(inputs=inputs), self.assertRaisesRegex(ValueError, "build input"):
                source.verify_archive(self.archive, dict(self.record, inputs=inputs))
        self.query.return_value = git_list().replace(b"100644", b"120000", 1)
        with self.assertRaisesRegex(ValueError, "Git entry"):
            source.verify_archive(self.archive, self.record)

    def test_invalid_draft_is_not_published(self):
        def partial(*args, **kwargs):
            zip_to(kwargs["stdout"], {})
        with patch.object(subprocess, "run", side_effect=partial), self.assertRaises(ValueError):
            self.export()
        self.assertEqual(list(self.folder.iterdir()), [self.build])

    def test_existing_receipt_is_never_replaced(self):
        self.checksum.write_bytes(b"untouched")
        with self.assertRaisesRegex(ValueError, "fresh"):
            self.export()
        self.assertFalse(self.archive.exists())
        zip_to(self.archive, FILES)
        with self.assertRaisesRegex(ValueError, "sidecar"):
            self.export(source.sha(self.archive))
        self.assertEqual(self.checksum.read_bytes(), b"untouched")


if __name__ == "__main__":
    unittest.main()
