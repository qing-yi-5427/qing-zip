"""Build and audit the Windows x64 native package, independently of the legacy UI."""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import re
import struct
import subprocess
import tomllib

import native_gpui as gpui
from native_icons import image_icons
from audit_pe_security import hardened_issues, imports, inspect, needs_private_runtime


ROOT = Path(__file__).resolve().parents[1]
TARGET = "x86_64-pc-windows-msvc"
TARGET_ROOT = ROOT / "native/target/hardened"
BIN = TARGET_ROOT / TARGET / "release"
IMAGES = ("qing-zip.exe", "qzip.exe", "qzip-worker.exe")
ARCHIVED_IMAGES = ("qing-zip.exe", "obz.exe", "obz-worker.exe")
MANIFESTS = {"qzip-rs/Cargo.toml": ["--bins"], "native/Cargo.toml": ["--bin", "qing-zip"]}
LOCKFILES = ("Cargo.lock", "qzip-rs/Cargo.lock")
CONFIG = ROOT / "native/release.toml"
BANNED_CRATES = re.compile(r"(?:tauri|webview2|wry|deno_core|v8|nodejs|quickjs|rquickjs)(?:$|[-_])")
BANNED_DLLS = {"qing_zip_app.dll", "webview2loader.dll", "msedgewebview2.dll",
               "node.dll", "libcef.dll", "javascriptcore.dll", "v8.dll", "jscript.dll",
               "jscript9.dll", "mshtml.dll"}


def package_images(names, *, historical=False):
    """Use a single naming generation. Only replay may accept the old one."""
    roots = {name for name in names if "/" not in name and name.lower().endswith(".exe")}
    zpaq = {name for name in names if name.lower().startswith("runtime/zpaq/")
            and name.lower().endswith(".exe")}
    if roots == set(IMAGES) and zpaq == {"runtime/zpaq/qzip-zpaq.exe"}:
        return IMAGES
    if historical and roots == set(ARCHIVED_IMAGES) and zpaq == {"runtime/zpaq/obz-zpaq.exe"}:
        return ARCHIVED_IMAGES
    raise ValueError("Unexpected native package layout or mixed helper generations")


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def cargo_package(relative):
    return tomllib.loads((ROOT / relative).read_text(encoding="utf-8"))["package"]


def numeric_version(version):
    # Windows VS_FIXEDFILEINFO has four unsigned 16-bit fields. Preserve the
    # complete SemVer prerelease label in the user-facing string properties.
    match = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?", version)
    if not match or any(int(v) > 65535 for v in match.groups()):
        raise ValueError(f"Invalid Windows package version {version!r}")
    return ".".join((*match.groups(), "0"))


def native_version():
    package = cargo_package("native/Cargo.toml")
    if package["name"] != "qing-zip":
        raise ValueError("Unexpected native desktop package")
    version = package["version"]
    numeric_version(version)
    # The GUI, dispatch host, model and CLI travel as one application. A
    # helper with its own installer-only interface has a separate version.
    for folder, name in (("qzip-rs", "qzip-rs"), ("qzip-gui", "qing-desktop"),
                         ("native-model", "qing-model")):
        other = cargo_package(f"{folder}/Cargo.toml")
        if other["name"] != name or other["version"] != version:
            raise ValueError(f"{folder} package must be {name} {version}")
    return version


def build_config(manifest):
    configs = ["--config", "native/release.toml"]
    if manifest == "native/Cargo.toml":
        configs.extend(["--config", gpui.CONFIG.relative_to(ROOT).as_posix()])
    return configs


def build_commands(cargo="cargo"):
    return [[cargo, *build_config(manifest), "build", "--target", TARGET,
             "--target-dir", "native/target/hardened", "--release", "--locked",
             "--message-format=json-render-diagnostics",
             "--manifest-path", manifest, *flags] for manifest, flags in MANIFESTS.items()]


def check_hardening():
    for var in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS"):
        if os.environ.get(var):
            raise ValueError(f"{var} would override the native build config")
    config = tomllib.loads(CONFIG.read_text(encoding="utf-8"))
    flags = config["target"][TARGET]["rustflags"]
    expected = ("target-feature=+crt-static", "control-flow-guard=yes", "link-arg=/CETCOMPAT",
                "link-arg=/DYNAMICBASE", "link-arg=/HIGHENTROPYVA", "link-arg=/NXCOMPAT",
                "link-arg=/Brepro", "link-arg=/PDBALTPATH:%_PDB%")
    if flags != [token for option in expected for token in ("-C", option)]:
        raise ValueError("Review changes to the x64 mitigation flags before packaging")
    return flags


def build_roots():
    """Rust applies the last matching remap, so put the most specific root last."""
    home = Path.home()
    cargo = Path(os.environ.get("CARGO_HOME") or home / ".cargo")
    if not cargo.is_absolute():
        cargo = ROOT / cargo
    paths = {home: "/user", cargo: "/cargo", ROOT: "/qing-zip"}
    return sorted(paths.items(), key=lambda pair: len(str(pair[0])))


def distribution_env():
    # Only the child Cargo build gets these machine-specific arguments. Preserve
    # every reviewed target flag, and never put local path values in receipts.
    flags = check_hardening()
    flags.append("--cfg=qing_packaged")
    for path, alias in build_roots():
        if "\x1f" in str(path):
            raise ValueError("Invalid build directory")
        flags.append(f"--remap-path-prefix={path}={alias}")
    return {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags)}


def check_build_paths(image):
    data = image.read_bytes().lower()
    for path, alias in build_roots():
        for spelling in {str(path), path.as_posix()}:
            if any(spelling.encode(codec).lower() in data for codec in ("utf-8", "utf-16-le")):
                raise ValueError(f"Local build path in {image.name} ({alias})")


def dependency_graph(cargo="cargo", *, offline=False, patched=False):
    """Actual Windows normal + build dependencies, excluding dev-only edges."""
    local = [cargo_package(name) for name in (*MANIFESTS, "qzip-gui/Cargo.toml",
                                               "native-model/Cargo.toml")]
    owned = {(p["name"], p["version"]) for p in local}
    packages = set()
    for manifest in MANIFESTS:
        command = [cargo, "tree", "--locked", "--manifest-path", manifest, "--target", TARGET,
                   "--prefix", "depth", "--edges", "normal,build", "--format", "#{p} <features={f}>"]
        if offline:
            command.append("--offline")
        raw = subprocess.check_output(command, cwd=ROOT, encoding="utf-8")
        if patched and manifest == "native/Cargo.toml":
            # The first tree permits Cargo to populate an empty registry cache.
            # Compare every edge and feature, not just the (name, version) set.
            gpui.prepare()
            actual = subprocess.check_output([cargo, *build_config(manifest), *command[1:]],
                                             cwd=ROOT, encoding="utf-8")
            gpui.check_graph(raw, actual)
        for line in raw.splitlines():
            match = re.match(r"^\d+#(\S+) v(\S+)", line)
            if not match:
                raise ValueError(f"Unexpected Cargo package line {line!r}")
            packages.add(match.groups())
    if not owned <= packages or not any(key[0] == "gpui" for key in packages):
        raise ValueError("Native package graph is incomplete")
    forbidden = sorted(name for name, _ in packages if BANNED_CRATES.match(name))
    if forbidden:
        raise ValueError(f"Unexpected web desktop or JS runtime dependencies: {forbidden}")
    return packages - owned


def notice_inventory(source, packages):
    """Choose records from the reviewed master inventory for this precise target."""
    header, sep, body = source.partition("Packages\n--------\n")
    if not sep:
        raise ValueError("Unrecognized inventory structure")
    header = header.replace("union of legacy Windows x64/ARM64 and native x64 graphs, including CLI and build dependencies.",
                            "locked Windows x64 native desktop, CLI and worker graphs with build dependencies.")
    header = header.replace(" The ARM64 runtime remains unmodified.", "")
    matches = list(re.finditer(r"^(\S+) (\S+) \|", body, re.MULTILINE))
    selected = {}
    for index, start in enumerate(matches):
        key = start.groups()
        if key not in packages:
            continue
        entry = body[start.start():matches[index+1].start() if index+1 < len(matches) else len(body)]
        if key in selected:
            raise ValueError(f"Duplicate dependency notice {key}")
        if "Notices: rust/" not in entry:
            raise ValueError(f"Missing dependency notice text {key}")
        selected[key] = entry
    missing = packages - selected.keys()
    if missing:
        raise ValueError(f"Missing notices for {len(missing)} dependencies: {sorted(missing)[:10]}")
    return (header + sep + "".join(selected.values())).encode("utf-8")


def audit_images(directory):
    """Do not load the images. Check normal/delay imports and reject old launchers."""
    results = {}
    for name in IMAGES:
        path = directory / name
        if path.resolve(strict=True) != path or not path.is_file():
            raise ValueError(f"Unexpected image location {path}")
        info = inspect(path)
        issues = hardened_issues(info, expected_machine="0x8664")
        modules = imports(path)
        issues.extend(f"unexpected import {dll}" for dll in modules
                      if needs_private_runtime(dll) or dll in BANNED_DLLS)
        data = path.read_bytes()
        if any("qing_zip_app.dll".encode(enc) in data for enc in ("ascii", "utf-16-le")):
            issues.append("legacy shared application loader")
        subsystem = struct.unpack_from("<H", data, struct.unpack_from("<I", data, 60)[0]+24+68)[0]
        if subsystem != (2 if name == "qing-zip.exe" else 3):
            issues.append("incorrect Windows subsystem")
        if issues:
            raise ValueError(f"Failed native image audit for {name}: {', '.join(issues)}")
        results[name] = {**info, "path": name, "imports": modules, "sha256": sha(path)}
    return results


def icon_images(icon):
    data = icon.read_bytes()
    zero, kind, count = struct.unpack_from("<HHH", data)
    if (zero, kind, count) != (0, 1, 12):
        raise ValueError("Unexpected icon directory")
    images = {}
    expected_offset = 6 + 16 * count
    for i in range(count):
        w, h, colors, reserved, planes, bits, size, offset = struct.unpack_from("<BBBBHHII", data, 6+16*i)
        if colors or reserved or offset != expected_offset:
            raise ValueError("Malformed ICO entries or padding")
        expected_offset += size
        png = data[offset:offset+size]
        w, h = w or 256, h or 256
        if (w != h or planes != 1 or bits != 32 or len(png) != size
                or not png.startswith(b"\x89PNG\r\n\x1a\n") or struct.unpack_from(">II", png, 16) != (w, h)):
            raise ValueError("Malformed generated icon")
        images[w] = png
    if (expected_offset != len(data) or
            sorted(images) != [16, 20, 24, 28, 32, 36, 40, 48, 64, 96, 128, 256]):
        raise ValueError("Incomplete native icon sizes")
    return images


def matching_icon(directory):
    # Cargo retains hashed build script outputs. Match the actual PE icon
    # group, not unrelated bytes elsewhere in the application.
    images = image_icons(directory / "qing-zip.exe")
    for candidate in sorted((directory / "build").glob("qing-zip-*/out/qing-zip.ico")):
        if candidate.resolve(strict=True) != candidate:
            continue
        try:
            if icon_images(candidate) != images:
                continue
            document_icons(candidate.parent, directory / "qing-zip.exe")
        except (OSError, ValueError, struct.error):
            # Cargo may still have an older set with the same application
            # logo. Only use the complete set matching the linked image.
            continue
        return candidate
    raise ValueError("No generated native/resources.rs icon matches the packaged GUI")


DOCUMENT_TYPES = ("zip", "7z", "rar", "tar", "archive")


def document_icons(directory, executable):
    """Tie every Explorer file to this build, never to a stale Cargo output."""
    directory = directory / "assets/icons"
    expected = {f"{kind}.ico" for kind in DOCUMENT_TYPES}
    if not directory.is_dir() or {file.name for file in directory.iterdir()} != expected:
        raise ValueError("Missing or unexpected Explorer artwork")
    binary = executable.read_bytes()
    # The build script links the immutable digest slice in DOCUMENT_TYPES
    # order. Do not assume a struct size, a section address or a pointer width.
    cursor = 0
    result = {}
    used = set()
    for kind in DOCUMENT_TYPES:
        path = directory / f"{kind}.ico"
        if path.resolve(strict=True) != path or not path.is_file():
            raise ValueError("Indirect Explorer artwork path")
        digest = sha(path)
        location = binary.find(bytes.fromhex(digest), cursor)
        if digest in used or location < 0:
            raise ValueError("Wrong Explorer artwork for this executable: " + kind)
        cursor = location + 32
        used.add(digest)
        images = icon_images(path)
        result[kind] = dict(sha256=digest, sizes={str(n): hashlib.sha256(png).hexdigest()
                                                for n, png in sorted(images.items())})
    return result
