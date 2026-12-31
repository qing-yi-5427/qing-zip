"""Creation evidence guards. No GUI, system configuration or external programs."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import creation_reader as reader
import workbench_options as options


class CreationEvidence(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()

    def test_runtime_matches_manifest_exactly(self):
        runtime = self.root / "runtime/7zip"
        runtime.mkdir(parents=True)
        exe, dll = runtime / "7z.exe", runtime / "7z.dll"
        exe.write_bytes(b"fixture console")
        dll.write_bytes(b"fixture support")
        manifest = {"files": {p.name: reader.digest(p) for p in (exe, dll)}}
        (runtime / "provenance.json").write_text(json.dumps(manifest), encoding="utf8")
        with patch.object(reader, "ROOT", self.root):
            def verify():
                return reader.checked_reader(self.root / "qing-zip.exe", False)

            self.assertEqual(verify(), exe)
            dll.write_bytes(b"different")
            with self.assertRaisesRegex(RuntimeError, "decoder set"):
                verify()
            dll.unlink()
            with self.assertRaisesRegex(RuntimeError, "decoder set"):
                verify()
            dll.write_bytes(b"fixture support")
            (runtime / "another.dll").write_bytes(b"additional file")
            with self.assertRaisesRegex(RuntimeError, "decoder set"):
                verify()

    def test_zip_requires_matching_source_method_and_bytes(self):
        path, source = self.root / "archive.zip", self.root / "记录.txt"
        source.write_bytes(b"example")
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as out:
            out.write(source, source.name)

        def verify(method):
            return reader.zip_evidence(None, self.root, path, method, source, b"example")

        self.assertEqual(verify("Deflate")["method"], 8)
        with self.assertRaisesRegex(RuntimeError, "method"):
            verify("Store")
        source.write_bytes(b"changed")
        with self.assertRaisesRegex(RuntimeError, "bytes differ"):
            verify("Deflate")

    def test_record_boundaries_and_unicode(self):
        header = "Solid = +\r\n----------\r\n"
        meta, files = reader.split_metadata(header + "Path = 记录 = 01.txt\r\n\r\nPath = b")
        self.assertEqual([f["Path"] for f in files], ["记录 = 01.txt", "b"])
        self.assertEqual(meta["Solid"], "+")
        for bad in ("Path = missing separator", header, header + "Size = 42"):
            with self.assertRaises(RuntimeError):
                reader.split_metadata(bad)

    def test_split_rejects_extra_empty_member_or_wrong_dictionary(self):
        folder = self.root / "samples"
        folder.mkdir()
        inputs = {"a": b"a", "b": b"b"}
        for name, value in inputs.items():
            (folder / name).write_bytes(value)
        for index, size in enumerate((1 << 20, 1 << 20, 50), 1):
            (self.root / f"samples.7z.{index:03}").write_bytes(bytes(size))
        members = [dict(Path="samples", Attributes="D", Size="0")]
        members.extend(dict(Path=f"samples\\{name}", Method="LZMA2:20", Size="1") for name in inputs)
        with patch.object(options, "seven_metadata", return_value=({"Solid": "+"}, members)), \
                patch.object(options, "contents", return_value=b"ab"):
            def verify():
                return options.check_volumes(None, self.root, folder, inputs)

            self.assertTrue(verify()["solid"])
            members.append(dict(Path="extra", Size="0"))
            with self.assertRaisesRegex(RuntimeError, "members"):
                verify()
            members.pop()
            members[1]["Method"] = "LZMA2:22"
            with self.assertRaisesRegex(RuntimeError, "dictionary"):
                verify()


if __name__ == "__main__":
    unittest.main()
