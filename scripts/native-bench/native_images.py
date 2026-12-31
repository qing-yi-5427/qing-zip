"""Image identities for the current package and the two reviewed old layouts.

Never discover a helper by looking for available executables. 0.18 is an
explicit reference role. AB25 shares its version number with newer builds,
so only the digest of the complete frozen receipt identifies it.
"""
import hashlib
import json
from pathlib import Path
from typing import NamedTuple


ROOT = Path(__file__).resolve().parents[2]
GUI = "qing-zip.exe"
AB25_GUI = "c84e1d9ae0274031185d059c60e4d5e94cc2638b62e12f3282c1722558cdc49d"
AB25 = "21629f47e67ca86902a204a088e44aa058cebe58751a570344bd286b312912f3"


class Helpers(NamedTuple):
    cli: str
    worker: str
    zpaq: str

    @property
    def images(self):
        return GUI, self.cli, self.worker

    def check(self, files):
        names = set(files)
        for required in (GUI, *self):
            if required not in names:
                raise RuntimeError("Missing packaged image: " + required)
        for path in names:
            key = path.replace("\\", "/").lower()
            if key in (*LEGACY_IMAGES, *CURRENT, GUI) and path not in (GUI, *self):
                raise RuntimeError("Unexpected packaged image: " + path)

    def payload(self, current):
        rename = dict(zip(CURRENT, self, strict=True))
        return {rename.get(name, name) for name in current}

    def runtime(self, files):
        """Compare like-for-like bytes after verifying the actual package names."""
        self.check(files)
        return {CURRENT.zpaq if k == self.zpaq else k: digest
                for k, digest in files.items() if k.startswith("runtime/")}


CURRENT = Helpers("qzip.exe", "qzip-worker.exe", "runtime/zpaq/qzip-zpaq.exe")
LEGACY_IMAGES = Helpers("obz.exe", "obz-worker.exe", "runtime/zpaq/obz-zpaq.exe")


def native_helpers(receipt_sha256):
    return LEGACY_IMAGES if receipt_sha256 == AB25 else CURRENT


def release_cli(exe, *, frozen=False):
    """Bind a fixture builder to its sibling GUI, CLI, worker and runtime."""
    dist = ROOT / "dist"
    folder = exe.parent
    manifest = folder.parent / "build.json"
    if (exe.name != GUI or folder.parent.parent != dist or exe.resolve(strict=True) != exe
            or manifest.resolve(strict=True) != manifest):
        raise RuntimeError(f"Expected a local portable GUI and receipt: {exe}")
    raw = manifest.read_bytes()
    pin = hashlib.sha256(raw).hexdigest()
    if frozen != (pin == AB25):
        raise RuntimeError(f"Unexpected package generation: {manifest}")
    helpers = native_helpers(pin)
    record = json.loads(raw)
    files = record["files"]
    helpers.check(files)
    inventory = (ROOT / "scripts/native-payload.txt").read_text(encoding="utf8").splitlines()
    expected = helpers.payload(inventory)
    if set(files) != expected:
        raise RuntimeError(f"Unexpected release inventory: {manifest} {sorted(set(files) ^ expected)}")
    if (folder.name != f"qing-zip-{record['version']}-portable"
            or record["target"] != "x86_64-pc-windows-msvc"
            or record["dirty"] or record["reused_existing_binaries"]
            or record["start_commit"] != record["end_commit"]
            or record["provenance"]["images"] != {k: files[k] for k in helpers.images}):
        raise RuntimeError(f"Unexpected Release provenance: {manifest}")
    actual = {p.relative_to(folder).as_posix() for p in folder.rglob("*") if p.is_file()}
    if actual != set(files):
        raise RuntimeError(f"Unexpected portable contents: {folder} {sorted(actual ^ set(files))}")
    for name in sorted(actual):
        path = folder / name
        if path.resolve(strict=True) != path:
            raise RuntimeError(f"Redirected package file: {path}")
        with path.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != files[name]:
                raise RuntimeError(f"Portable SHA-256 mismatch: {path}")
    return folder / helpers.cli
