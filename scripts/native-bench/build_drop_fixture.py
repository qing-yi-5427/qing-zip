"""Build the private, non-distributable UIA drop-target executable offline.

The test-only callback is added to a fresh, verified GPUI source tree under
qzip-gui/target. No native source, delivery, shared target or Cargo cache changes.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import native_gpui as g

AREA = g.ROOT / "qzip-gui/target"
FIXTURE = HERE / "ole_fixture.rs"
WIN = "src/platform/windows/window.rs"
WINDOW = "src/window.rs"
FILES = ("qing-zip.exe", "qzip.exe", "qzip-worker.exe")
TAG = "private-ole-target-v1"
_BINDINGS = (
    ("fn register_drag_drop(window:",
     '#[path="ole_fixture.rs"]\nmod ole_fixture;\n\nfn register_drag_drop(window:'),
    ("    let drag_drop_handler: IDropTarget = handler.into();",
     "    let drag_drop_handler: IDropTarget = handler.into();\n"
     "    ole_fixture::register(window_handle, &drag_drop_handler);"),
    ("    if msg == WM_NCCREATE {",
     "    if msg == WM_APP + 0x576 {\n"
     "        return ole_fixture::dispatch(hwnd, wparam, lparam).unwrap_or(LRESULT(-1));\n"
     "    }\n"
     "    if msg == WM_NCDESTROY { ole_fixture::unregister(hwnd); }\n"
     "    if msg == WM_NCCREATE {"),
)


def bind(text, *, undo=False):
    """Apply only the reviewed STA callback. Reverse it before each test launch."""
    for original, replacement in _BINDINGS:
        before, after = (replacement, original) if undo else (original, replacement)
        g.check(text.count(before) == 1, "GPUI test bindings need review")
        text = text.replace(before, after)
    return text


def checked_file(path):
    g.check(path.resolve(strict=True) == path and path.is_file(),
            "unexpected fixture file location")
    return path.read_bytes()


def verify(exe):
    """A receipt alone must not silently authorize an older or relocated fixture."""
    bundle = exe.parent.parent
    g.check(bundle.parent == AREA and exe == bundle / "bin" / FILES[0],
            "use the fixture under qzip-gui/target")
    try:
        meta = json.loads(checked_file(exe.with_name("fixture.json")).decode("utf8"))
    except (UnicodeError, json.JSONDecodeError) as err:
        raise ValueError("Unreadable fixture manifest, build into a fresh directory") from err
    g.check(isinstance(meta, dict) and meta.get("kind") == TAG
            and isinstance(meta.get("files"), dict) and set(meta["files"]) == set(FILES)
            and isinstance(meta.get("reviewed"), dict), "invalid fixture manifest")
    g.verified_patches(g.PATCHES)
    reviewed = meta["reviewed"]
    g.check(reviewed.get("crate_sha256") == g.CRATE_SHA
            and reviewed.get("patches") == [g.patch_metadata(patch) for patch in g.PATCHES],
            "the fixture predates the current GPUI configuration")
    source = bundle / g.NAME
    current = checked_file(source / WIN)
    original = bind(current.decode("utf8"), undo=True).encode("utf8")
    # A later reviewed layer can change the same window source. Each
    # overlap was checked against its exact prerequisite above.
    expected = {c.file: c.modified for patch in g.PATCHES for c in patch.changes}
    g.check(g.DROP in g.PATCHES and reviewed.get("drop_patch") == g.DROP.sha256
            and g.sha(current) == meta.get("source")
            and g.sha(original) == reviewed.get("target_before_fixture") == expected[WIN]
            and g.sha(checked_file(source / WINDOW)) == reviewed.get("window") == expected[WINDOW],
            "unexpected GPUI drop implementation")
    g.check(g.sha(checked_file((source / WIN).with_name(FIXTURE.name))) ==
            meta.get("fixture") == g.sha(checked_file(FIXTURE)), "stale OLE test fixture")
    for name in FILES:
        data = checked_file(exe.with_name(name))
        g.check(data.startswith(b"MZ") and g.sha(data) == meta["files"][name],
                "incomplete or modified fixture executable")
    return meta


def install(bundle):
    g.check(not bundle.exists(), "Use a fresh experiment directory")
    source = bundle / g.NAME
    reviewed = g.prepare(bundle)
    g.check(g.DROP in g.PATCHES, "The reviewed drop patch is missing")
    target = source / WIN
    original = target.read_text("utf8")
    g.check("fn drop_paths(data: &IDataObject)" in original and
            "cx.stop_active_drag(self)" in (source / WINDOW).read_text("utf8"),
            "Use the reviewed file drop patch")
    reviewed.update(drop_patch=g.DROP.sha256,
                    target_before_fixture=g.sha(target.read_bytes()),
                    window=g.sha((source / WINDOW).read_bytes()))
    # Bind to the same STA target our temporary GPUI build registers with OLE.
    # No pointer transfer or unowned window enumeration.
    source_text = bind(original)
    target.write_text(source_text, encoding="utf8", newline="\n")
    (target.parent / FIXTURE.name).write_bytes(FIXTURE.read_bytes())
    return reviewed


def stage(bundle, target, reviewed):
    out = bundle / "bin"
    out.mkdir(exist_ok=False)
    for name in FILES:
        data = (target / "debug" / name).read_bytes()
        if name == "qing-zip.exe":
            g.check(b"ole_fixture.rs" in data, "Expected an instrumented debug build")
        with (out / name).open("xb") as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
    manifest = dict(kind=TAG, reviewed=reviewed,
                    fixture=g.sha(FIXTURE.read_bytes()),
                    source=g.sha((bundle / g.NAME / WIN).read_bytes()),
                    files={n: g.sha((out / n).read_bytes()) for n in FILES})
    with (out / "fixture.json").open("x", encoding="utf8") as stream:
        json.dump(manifest, stream, indent=2)
        stream.flush()
        os.fsync(stream.fileno())
    verify(out / FILES[0])
    print(out / FILES[0], flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--name", default="ole-private")
    parser.add_argument("--jobs", type=int, default=2, choices=range(1, 9))
    args = parser.parse_args()
    g.check(args.name.startswith(("ole-", "drop-")) and args.name.isascii()
            and args.name.replace("-", "").isalnum(),
            "Expected a simple name starting with ole- or drop-")
    bundle = AREA / args.name
    # A different fixture cannot inherit object files from an interrupted build.
    target = bundle / "cargo-target"
    g.check(target.resolve() == target and target != bundle,
            "Unexpected target path")
    reviewed = install(bundle)
    shared = ["--offline", "--locked", "--target-dir", str(target), "-j", str(args.jobs)]
    subprocess.run(["cargo", "build", "--manifest-path", str(g.ROOT / "qzip-rs/Cargo.toml"),
                    "--bins", *shared], check=True)
    subprocess.run(["cargo", "--config", str(bundle / g.CONFIG.name), "build",
                    "--manifest-path", str(g.ROOT / "native/Cargo.toml"),
                    "--bin", "qing-zip", *shared], check=True)
    stage(bundle, target, reviewed)


if __name__ == "__main__":
    main()
