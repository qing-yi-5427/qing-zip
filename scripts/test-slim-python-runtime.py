"""Exercise the packaged x64 Python workers against local archive fixtures."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
import zipfile
import zlib

from audit_pe_security import imports
from slim_python_runtime import STDLIB, stage_python_runtime
from x64_runtime import checked_files, read_manifest


ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "runtime/python"
FIXTURES = ROOT / "qzip-rs/tests/fixtures"
LEGACY = FIXTURES / "legacy"
LICENSE_SHA = "c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4"


class WorkerRuntime(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        temp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(temp.cleanup)
        cls.work = Path(temp.name).resolve()
        cls.python = cls.work / "worker 测试"
        stage_python_runtime(SOURCE, cls.python)

    def test_inventory_and_unmodified_bytecode(self):
        record = read_manifest(self.python / "provenance.json")
        self.assertEqual(record["upstream_files"], read_manifest(SOURCE / "provenance.json")["files"])
        files = checked_files(self.python, record["files"])
        self.assertEqual(set(self.python.iterdir()), {*files, self.python / "provenance.json"})
        # A build host's installed VC runtime could mask missing private DLLs.
        for path in files:
            if path.name not in {STDLIB, "acefile.py"}:
                self.assertEqual(path.read_bytes(), (SOURCE / path.name).read_bytes())
            if path.suffix in {".exe", ".dll", ".pyd"}:
                for dependency in set(imports(path)) & record["upstream_files"].keys():
                    self.assertIn(dependency, record["files"], path.name)
        with zipfile.ZipFile(SOURCE / STDLIB) as old, zipfile.ZipFile(self.python / STDLIB) as new:
            self.assertLess(len(new.namelist()), len(old.namelist()))
            self.assertFalse([n for n in old.namelist() if n.startswith("encodings/") and n not in new.namelist()])
            for name in new.namelist():
                self.assertEqual(new.read(name), old.read(name), name)
        with self.assertRaises(FileExistsError):
            stage_python_runtime(SOURCE, self.python)

    def test_only_windows_checks_changed_in_acefile(self):
        record = read_manifest(self.python / "provenance.json")
        original = (SOURCE / "acefile.py").read_bytes()
        staged = (self.python / "acefile.py").read_bytes()
        self.assertEqual(record["acefile_source"]["sha256"], hashlib.sha256(original).hexdigest())
        self.assertEqual(staged.count(b"sys.platform == 'win32'"), 2)
        self.assertEqual(staged.count(b"sys.platform != 'win32'"), 1)
        self.assertNotIn(b"platform.system()", staged)
        restored = (staged.replace(b"# qing-zip x64 uses sys.platform for Windows checks.", b"import platform")
                    .replace(b"sys.platform == 'win32'", b"platform.system() == 'Windows'")
                    .replace(b"sys.platform != 'win32'", b"platform.system() != 'Windows'"))
        self.assertEqual(restored, original)

    def test_unshipped_inputs_still_require_valid_hashes(self):
        copy = self.work / "tampered"
        shutil.copytree(SOURCE, copy)
        (copy / "_ssl.pyd").write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "_ssl.pyd"):
            stage_python_runtime(copy, self.work / "rejected")
        shutil.copyfile(SOURCE / "_ssl.pyd", copy / "_ssl.pyd")
        (copy / "acefile.py").write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "acefile.py"):
            stage_python_runtime(copy, self.work / "rejected")
        self.assertFalse((self.work / "rejected").exists())

    def worker(self, *args, request=None, error=False):
        result = subprocess.run(
            [self.python / "python.exe", "-I", "-B", *args], cwd=self.python,
            env={**os.environ, "ACEFILE_FORCE_ACEBITSTREAM": "0", "PYTHONPATH": str(SOURCE)},
            input=json.dumps(request, ensure_ascii=False).encode() if request else b"",
            timeout=60, capture_output=True,
        )
        self.assertEqual(result.returncode, int(error), (result.stdout, result.stderr))
        return result

    def test_isolation_code_pages_and_windows_checks(self):
        probe = """
import pathlib, sys
base = pathlib.Path(sys.executable).parent
assert list(map(pathlib.Path, sys.path)) == [base / 'python314.zip', base]
import acefile
assert sys.platform == 'win32'
assert acefile.SetFileSecurity is not None and acefile.SetFileAttributes is not None
print(acefile.AceMember.RESERVED_NAMES)
assert acefile.AceMember._sanitize_filename(b'CON') == '_CON'
for cp in ('cp437', 'cp850', 'cp1251', 'cp932', 'cp936', 'cp949', 'cp950',
           'cp20127', 'cp54936', 'gb18030', 'utf-8', 'mbcs', 'oem'):
    try:
        print(cp, ascii(bytes(range(256)).decode(cp, errors='replace')))
    except LookupError:
        print(cp, 'unavailable')
"""
        # Some Windows code pages depend on the OS image or active locale.
        original = "import platform; assert platform.system() == 'Windows'\n" + probe
        expected = subprocess.check_output(
            [SOURCE / "python.exe", "-I", "-B", "-c", original], cwd=SOURCE, timeout=60,
            env={**os.environ, "ACEFILE_FORCE_ACEBITSTREAM": "0"},
        )
        probe += "\nassert not {'platform', '_wmi', '_socket', 'subprocess'} & sys.modules.keys()"
        self.assertEqual(self.worker("-c", probe).stdout, expected)
        invalid = self.ace(LEGACY / "license1.ace", error=True, encoding="cp9999999")
        self.assertIn("LookupError", invalid["error"])

    def ace(self, source, error=False, **kwargs):
        request = dict(action="list", path=str(source), encoding="cp437")
        request.update(kwargs)
        result = self.worker("ace_worker.py", request=request, error=error)
        self.assertEqual(result.stderr, b"")
        return json.loads(result.stdout)

    def test_ace_extraction_and_password_errors(self):
        # Both LICENSE fixtures have identical compressed bytes. Reuse the
        # encrypted stream under the ACE2 header, with a CP936 member name.
        data = bytearray((LEGACY / "license2.ace").read_bytes())
        start = 4 + int.from_bytes(data[2:4], "little")
        end = start + 4 + int.from_bytes(data[start+2:start+4], "little")
        self.assertEqual(data[end:], (LEGACY / "license1.ace").read_bytes()[end:])
        data[start + 6] |= 0x40
        data[end-7:end] = "中文.7z".encode("cp936")
        crc = ~zlib.crc32(data[start+4:end]) & 0xffff
        data[start:start+2] = crc.to_bytes(2, "little")
        data[end:] = (LEGACY / "encrypted-license.ace").read_bytes()[end:]
        encrypted2 = self.work / "加密.ace"
        encrypted2.write_bytes(data)
        for archive, enc, member, encrypted, digest in (
            (LEGACY / "license1.ace", "cp437", "LICENSE", False, LICENSE_SHA),
            (LEGACY / "license2.ace", "utf-8", "LICENSE", False, LICENSE_SHA),
            (LEGACY / "encrypted-license.ace", "cp437", "LICENSE", True, LICENSE_SHA),
            (encrypted2, "cp936", "中文.7z", True, LICENSE_SHA),
            (LEGACY / "multi/unarc.ace", "cp437", "UNARC", False,
             "37b58726e3edce686c8068888528f4439d6dcb7a3ebe3971f058ecdf49055445"),
        ):
            with self.subTest(archive=archive):
                row, = self.ace(archive, encoding=enc)
                self.assertEqual((row["name"], row["encrypted"]), (member, encrypted))
                if archive == encrypted2:
                    self.assertEqual(row["method"], "ACE2")
                for password in (["obz-fixture", "wrong", None] if encrypted else [None]):
                    with tempfile.TemporaryDirectory(dir=self.work) as stage:
                        error = encrypted and password != "obz-fixture"
                        reply = self.ace(archive, error, encoding=enc, action="decode", stage=stage,
                                         selected=[member], password=password)
                        if error:
                            self.assertIn("EncryptedArchiveError", reply["error"])
                        else:
                            self.assertEqual(reply, {"ok": True})
                            self.assertEqual(hashlib.sha256((Path(stage) / "0.bin").read_bytes()).hexdigest(), digest)

    def test_disc_decoders_and_corrupt_header(self):
        iso = (FIXTURES / "original-bandizip/libarchive.iso").read_bytes()
        for name in ("deflate.daa", "method1.isz", "method2.isz", "method3.isz"):
            output = self.work / (name + ".iso")
            self.worker("disc_worker.py", FIXTURES / "disc" / name, output)
            self.assertEqual(output.read_bytes(), iso)
        bad = self.work / "bad.daa"
        data = bytearray((FIXTURES / "disc/deflate.daa").read_bytes())
        data[72] ^= 1
        bad.write_bytes(data)
        result = self.worker("disc_worker.py", bad, self.work / "bad.iso", error=True)
        self.assertIn(b"CRC mismatch", result.stderr)


if __name__ == "__main__":
    unittest.main()
