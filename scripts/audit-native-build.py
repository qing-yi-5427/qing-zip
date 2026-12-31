"""Read-only review of a clean, locally retained native build. Never runs its programs."""
import argparse
import hashlib
import json
from pathlib import Path, PureWindowsPath
import re
import subprocess
import tempfile
import zipfile

import native_gpui as gpui
from native_build import IMAGES, ROOT, TARGET, document_icons, numeric_version, package_images, sha
from native_icons import image_icons, verify_icons
from native_installer import unpack
from native_package import manifest
from native_provenance import ARTIFACTS, SOURCES, checked_receipt


def require(ok, message):
    if not ok:
        raise ValueError(message)


def committed_sources(commit, inputs):
    """Replay source_snapshot in Windows path order without changing the checkout."""
    require(re.fullmatch("[0-9a-f]{40}", commit), "Expected a full commit id")
    entries = subprocess.check_output(
        ["git", "ls-tree", "-rz", commit, "--", *SOURCES, "scripts", "native/patches",
         "docs", "LICENSE", "SECURITY.md"], cwd=ROOT)
    selected = {}
    for entry in entries.rstrip(b"\0").split(b"\0"):
        attrs, name = entry.split(b"\t", 1)
        path = name.decode("utf-8")
        source = any(path == item or path.startswith(item + "/") for item in SOURCES)
        if source or path in inputs:
            mode, kind, oid = attrs.split()
            require(kind == b"blob" and mode in (b"100644", b"100755"), "Unexpected input " + path)
            selected[path] = oid, source
    require(inputs.keys() <= selected.keys(), "Missing tracked packaging inputs")
    ordered = sorted(selected, key=PureWindowsPath)
    objects = b"".join(selected[name][0] + b"\n" for name in ordered)
    raw = subprocess.check_output(["git", "cat-file", "--batch"], cwd=ROOT, input=objects)
    index, count, start = hashlib.sha256(), 0, 0
    for name in ordered:
        end = raw.index(b"\n", start)
        oid, kind, size = raw[start:end].split()
        require(oid == selected[name][0] and kind == b"blob", "Wrong object for " + name)
        start = end + 1 + int(size)
        digest = hashlib.sha256(memoryview(raw)[end+1:start]).hexdigest()
        require(raw[start:start+1] == b"\n", "Truncated object " + name)
        start += 1
        if name in inputs:
            require(digest == inputs[name], "Changed packaging input " + name)
        if selected[name][1]:
            index.update(f"{digest}  {name}\n".encode("utf-8"))
            count += 1
    require(start == len(raw), "Trailing git objects")
    return dict(files=count, sha256=index.hexdigest())


def approved_patches(schema, gpui_record):
    # AB15 and later use the same receipt schema.
    # Require a complete known set, in the reviewed order.
    require(schema in (1, 2), "Unknown GPUI receipt schema")
    if schema == 1:
        return (gpui.D3D,)
    for group in gpui.RELEASE_SETS:
        if gpui_record.get("patches") == [gpui.patch_metadata(p) for p in group]:
            return group
    raise ValueError("Unknown GPUI patch set")


def compiler_inputs(build):
    record = build["provenance"].copy()
    record.pop("receipt_sha256")
    require(checked_receipt(record) == build["provenance"], "Wrong local build receipt")
    require(record["target"] == build["target"] == TARGET and
            record["rustflags"] == build["rustflags"], "Different target or compiler flags")
    patches = approved_patches(record["schema"], record["gpui"])
    copy = gpui.verify(patches=patches)
    for patch in copy["patches"]:
        require(build["inputs"][patch["patch"]] == patch["patch_sha256"], "Different patch input")
    if record["schema"] == 1:
        patch, = copy.pop("patches")
        change, = patch["changes"]
        copy.update(modified_file=change.pop("file"), patch_sha256=patch["patch_sha256"], **change)
    require(copy == record["gpui"], "GPUI source or Cargo override differs from receipt")
    source = gpui.bundle_for(patches) / gpui.NAME
    manifests = {name: value[0] for name, value in ARTIFACTS.items()}
    images = package_images(build["files"], historical=True)
    for actual, current in zip(images, IMAGES, strict=True):
        manifests[actual.removesuffix(".exe")] = manifests.pop(current.removesuffix(".exe"))
    manifests["gpui"] = (source / "Cargo.toml").relative_to(ROOT).as_posix()
    require(manifests == record["manifests"], "Different compiler inputs")
    require({name: build["files"][name] for name in images} == record["images"],
            "Portable binaries differ from build receipt")
    return record


def artifacts(directory, build):
    numeric_version(build["version"])
    stem = "qing-zip-" + build["version"]
    files = build["files"]
    names = {stem + suffix for suffix in ("-portable.zip", "-setup.exe", "-engine-sources.zip")}
    require(names == build["artifacts"].keys(), "Unexpected output list")
    for name in names:
        path = directory / name
        digest = sha(path)
        require(build["artifacts"][name] == dict(bytes=path.stat().st_size, sha256=digest),
                "Output differs from build receipt " + name)
        sidecar = (directory / (name + ".sha256")).read_text(encoding="ascii")
        require(sidecar == f"{digest}  {name}\n", "Wrong sidecar " + name)
    # Review each package against its own committed allowlist. New
    # Explorer assets must not invalidate older, independently pinned AB runs.
    key = "scripts/native-payload.txt"
    layout = subprocess.check_output(["git", "show", f"{build['start_commit']}:{key}"], cwd=ROOT)
    require(hashlib.sha256(layout).hexdigest() == build["inputs"][key],
            "Committed layout differs from package inputs")
    stage = directory / (stem + "-portable")
    require(manifest(stage, audited_layout=layout) == files, "Different portable files")
    if b"assets/icons/" in layout or "document_icons" in build:
        require(document_icons(stage, stage/"qing-zip.exe") == build["document_icons"],
                "Different Explorer icons or wrong application")
    with zipfile.ZipFile(directory / (stem + "-portable.zip")) as bundle:
        require(bundle.namelist() == sorted(files), "Unexpected portable ZIP members")
        for name, expected in files.items():
            with bundle.open(name) as stream:
                require(hashlib.file_digest(stream, "sha256").hexdigest() == expected,
                        "Different portable ZIP file " + name)
    with zipfile.ZipFile(directory / (stem + "-engine-sources.zip")) as sources:
        require(sources.testzip() is None, "Source ZIP CRC failed")
        return len(sources.namelist())


def packaged_icons(directory, build):
    """Check the active application and both bootstrap groups without running them."""
    numeric_version(build["version"])
    stem = "qing-zip-" + build["version"]
    setup = directory / (stem + "-setup.exe")
    images = image_icons(directory / (stem + "-portable") / "qing-zip.exe")
    with tempfile.TemporaryDirectory(prefix="qing-icon-audit-") as work:
        target = Path(work).resolve() / "unpacked"
        inventory = unpack(setup, target)
        name = "$PLUGINSDIR/payload/Uninstall.exe"
        require(inventory.get(name) == build["nsis_extras"]["Uninstall.exe"],
                "Different embedded uninstaller")
        hashes = verify_icons(images, setup, target / name)
    require(len(hashes) == 12 and hashes == build["nsis"]["icon_png_sha256"] and
            hashes["128"] == build["files"]["assets/qing-zip.png"],
            "Different active icons or portable artwork")
    return hashes


def audit(path, digest, *, icons=False):
    raw = path.read_bytes()
    require(hashlib.sha256(raw).hexdigest() == digest, "Wrong build.json")
    build = json.loads(raw)
    commit = build["start_commit"]
    require(build["dirty"] is False and commit == build["end_commit"], "Need a clean build")
    record = compiler_inputs(build)
    require(committed_sources(commit, build["inputs"]) == record["sources"],
            "Compiled sources do not match the Git commit")
    members = artifacts(path.parent, build)
    if icons:
        print("Matching application, setup and uninstall icon sizes:", *packaged_icons(path.parent, build))
    print(commit, "schema", record["schema"], "GPUI", record["gpui"]["tree_sha256"])
    print(record["sources"]["files"], "source files,", len(build["inputs"]), "packaging inputs,",
          len(build["files"]), "portable files,", members, "engine source entries")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=Path, help="Retained build.json")
    parser.add_argument("sha256", help="Expected build.json SHA-256 from a trusted record")
    parser.add_argument("--icons", action="store_true",
                        help="Unpack to temporary storage with reviewed 7-Zip and check all icon groups")
    args = parser.parse_args()
    audit(args.build.resolve(strict=True), args.sha256, icons=args.icons)
