"""Stage offline documentation and byte-preserving notices for the x64 package."""
import hashlib
import io
import json
import shutil
import zipfile
from pathlib import Path


# Historical collections included compressed fixtures and Windows LicenseProtection
# source. Keep the real root licenses and any other nested copyright notices.
NON_NOTICE_TREES = {
    "licenses/rust/unarc-rs-0.8.0/tests",
    "licenses/rust/windows-0.62.2/src",
    "licenses/rust/windows-sys-0.59.0/src",
    "licenses/rust/windows-sys-0.61.2/src",
}

# Relative to runtime, like x64_runtime_files(). Verify the loose originals
# against the runtime manifests before substituting their packaged form.
ZPAQ_SOURCE_FILES = frozenset(
    Path("zpaq") / name for name in
    ("libzpaq.cpp", "libzpaq.h", "zpaq.cpp", "Makefile", "readme.txt", "zpaq.pod")
)


def _write_zip(path: Path, entries: dict[str, bytes]):
    # Avoid machine-specific timestamps and permissions in the nested archives.
    with zipfile.ZipFile(path, "x") as archive:
        for name, data in sorted(entries.items()):
            archive.writestr(zipfile.ZipInfo(name), data,
                             compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    with zipfile.ZipFile(path) as archive:
        if set(archive.namelist()) != set(entries) or any(
                archive.read(name) != data for name, data in entries.items()):
            raise ValueError(f"Resource archive verification failed: {path}")


def _rust_bundle(path: Path, notices: dict[str, bytes]):
    """Coalesce only byte-identical files. Preserve BOMs and original line endings."""
    by_content = {}
    for name, data in sorted(notices.items()):
        data.decode("utf-8")  # Fail if a future notice cannot be read in the combined text.
        by_content.setdefault(data, []).append(name)

    text = bytearray(b"\xef\xbb\xbfRust licenses and notices\r\n")
    records = []
    for data, names in by_content.items():
        text.extend(("\r\n" + "=" * 72 + "\r\n" + "\r\n".join(names) +
                     "\r\n" + "-" * 72 + "\r\n").encode("utf-8"))
        records.append({"paths": names, "offset": len(text), "size": len(data),
                        "sha256": hashlib.sha256(data).hexdigest()})
        text.extend(data)
        text.extend(b"\r\n")
    _write_zip(path, {
        "RUST-LICENSES.txt": bytes(text),
        "index.json": json.dumps(records, ensure_ascii=False, indent=2).encode("utf-8"),
    })


def _stage_licenses(root: Path, stage: Path):
    source = root / "licenses"
    target = stage / "licenses"
    target.mkdir()
    rust = {}
    excluded = tuple(name + "/" for name in NON_NOTICE_TREES)
    for path in sorted(source.rglob("*")):
        relative = path.relative_to(source)
        if "__pycache__" in relative.parts or path.name == "generate.py" or path.suffix == ".pyc":
            continue
        if path.relative_to(root).as_posix().startswith(excluded):
            continue
        if path.resolve(strict=True) != path:
            raise ValueError(f"Redirected license input: {path}")
        if path.is_dir():
            continue
        if relative.parts[0] == "rust":
            rust[relative.as_posix()] = path.read_bytes()
        else:
            destination = target / relative
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, destination)

    inventory = target / "THIRD-PARTY-NOTICES.txt"
    original = inventory.read_bytes()
    referenced = {name.strip() for line in original.decode("utf-8").splitlines()
                  if line.strip().startswith("Notices: rust/")
                  for name in line.split("Notices: ", 1)[1].split(",")}
    if not referenced or referenced - rust.keys():
        raise ValueError(f"Missing Rust notices or empty inventory: {sorted(referenced - rust.keys())}")
    _rust_bundle(target / "rust-notices.zip", rust)
    guide = (
        "离线许可和源码\r\n"
        "打开同目录的 rust-notices.zip，在 RUST-LICENSES.txt 中搜索下列 rust/ 路径即可阅读原文。\r\n"
        "原文完全相同的文件共用一段正文，每段上方列出所有对应路径。\r\n"
        "ZPAQ 的完整源码和构建说明在安装目录的 runtime/zpaq/sources.zip 中。\r\n\r\n"
        "Offline licenses and sources\r\n"
        "For each rust/ path below, open rust-notices.zip and search RUST-LICENSES.txt for that path.\r\n"
        "Each heading lists every path sharing the exact same original bytes. To reconstruct each file\r\n"
        "under licenses/, read size bytes at the zero-based byte offset in RUST-LICENSES.txt for each\r\n"
        "index.json record, verify sha256, and use those bytes for every entry in paths.\r\n"
        "Extract runtime/zpaq/sources.zip together into one folder to build the modified ZPAQ helper.\r\n\r\n"
    )
    inventory.write_bytes(guide.encode("utf-8") + original)


def stage_resources(root: Path, stage: Path):
    """Populate a fresh x64 stage. The caller copies runtime files except ZPAQ_SOURCE_FILES."""
    root = root.resolve(strict=True)
    assets = stage / "assets"
    assets.mkdir()
    # make_icon.py derives this 128 px PNG from the 1254 px logo. README displays it at 96 px.
    shutil.copyfile(root / "obz-gui/frontend/app-icon.png", assets / "qing-zip.png")
    (assets / "screenshots").mkdir()
    # Only the packaged README uses these lossless copies. Keep the original
    # PNGs and links in the repository and in standalone ARM64 packages.
    from PIL import Image
    readme = stage / "README.md"
    contents = (root / "README.md").read_bytes()
    for name in ("workspace", "workspace-dark", "settings"):
        source = f"assets/screenshots/{name}.png"
        target = f"assets/screenshots/{name}.webp"
        if source.encode() not in contents:
            raise ValueError(f"Missing README image reference: {source}")
        with Image.open(root / source) as image:
            if image.info.get("icc_profile") or getattr(image, "is_animated", False):
                raise ValueError(f"Review color profile or animation before converting {source}")
            output = io.BytesIO()
            image.save(output, format="WEBP", lossless=True, quality=100, method=6, exact=True)
            output.seek(0)
            with Image.open(output) as decoded:
                if decoded.size != image.size or decoded.convert("RGBA").tobytes() != image.convert("RGBA").tobytes():
                    raise ValueError(f"Image pixels changed: {source}")
            (stage / target).write_bytes(output.getvalue())
        contents = contents.replace(source.encode(), target.encode())
    readme.write_bytes(contents)

    _stage_licenses(root, stage)
    zpaq = stage / "runtime/zpaq"
    zpaq.mkdir(parents=True, exist_ok=True)
    # Keep the license and provenance beside the executable and in the standalone
    # source archive. Its root follows the Makefile's original relative layout.
    members = ZPAQ_SOURCE_FILES | {Path("zpaq/COPYING"), Path("zpaq/SOURCE.json")}
    _write_zip(zpaq / "sources.zip", {p.name: (root / "runtime" / p).read_bytes() for p in members})
