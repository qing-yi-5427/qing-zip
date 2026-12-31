"""Prepare the reviewed Windows GPUI source without editing Cargo's global cache."""
from __future__ import annotations

from dataclasses import dataclass
import hashlib
from io import BytesIO
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]
VERSION = "0.2.2"
NAME = f"gpui-{VERSION}"
CRATE_SHA = "979b45cfa6ec723b6f42330915a1b3769b930d02b2d505f9697f8ca602bee707"


@dataclass(frozen=True)
class Change:
    file: str
    original: str
    modified: str


@dataclass(frozen=True)
class Patch:
    name: str
    sha256: str
    description: str
    changes: tuple[Change, ...]

    @property
    def path(self):
        return ROOT / f"native/patches/{NAME}-{self.name}.patch"


D3D = Patch(
    "d3d", "3703cc5e186732d2de14c76db6e922133b4374dda2070cd6a324f1964a4774b0",
    "reuse the Direct3D device and immediate context that passed the existing feature checks",
    (Change("src/platform/windows/directx_devices.rs",
            "59c05d392ff2c23e4733115a93be40db086a5c0ffb3565c585c56ab2712c3337",
            "5049c66ab8363d8f0bc2478f87418276e8a299ade1c66baaa0afbd054cea7214"),),
)
DROP = Patch(
    "drop", "b780e3160221e4929550b92983f266f0f9dcc396460f67f9c1b7336a955ca360",
    "handle Windows file drops, release the data medium and clear hover state on cancellation",
    (Change("src/platform/windows/window.rs",
            "e8d8ce5c589e72ed3d6b86d8008b8e1cc0d4c471c272fd8e6c6f38351a714493",
            "7a37a513f71ccd4c6804a1573e437559e1d7e4352496569602d54f5c592d5d00"),
     Change("src/window.rs",
            "40d58470971ccd658ead4d4f788219658fb68b9486aff73e143835c09237ab18",
            "a5a00ce1a73887c5daac0b75d9d6ed744c656fcd56ddf2428ea734d27862b6ce")),
)
CJK = Patch(
    "cjk", "06cd7e97922c0e750896acd3e5eaf5fd6dec4b23b8c5f25669e3f5de110beacc",
    "keep Chinese punctuation with adjacent text when wrapping labels",
    (Change("src/text_system/line_layout.rs",
            "067c04f120589b85e52d5adddb86cfea53e8cad677a0b318a4342cc71a4ac24f",
            "82b260c91f01e07621f13a448e060f6fcb7b79ccc3d6783a4e41b824879dc0d1"),),
)
DIRECTWRITE = Patch(
    "directwrite", "def370e87e8d4fb464c92880cb8fba100d07ae8d41614a2718f164a7df8d3416",
    "open the system font collection without forcing an update until a lookup fails",
    (Change("src/platform/windows/direct_write.rs",
            "8047a0130272466935edd5c8a57aa309d3a3efbffdfe7c175cc5b3082566820c",
            "4fbe61aea2cacfee6004c434b4cd6258d0ae95bf39136e994e18532538332331"),),
)
FRAMES = Patch(
    "frames", "721d72149fca9d469056a43a4e432ac2df34b3d6b1b13eafd21885ec0432a003",
    "wake the Windows frame thread on demand while preserving input and animation cadence",
    (Change("src/platform.rs",
            "7106499142d5416edaf44168da5c7dcd778c527398cb86e487131ba6689b94ff",
            "1e6697fec61afe99c91558aa0996d8035b9bf283192507974cfa95632678a316"),
     Change("src/platform/windows/platform.rs",
            "81ca3093537e9320e2e8a28bc15d9883080546b96a685c0662158d853e090334",
            "7a6a10c06ff5cad8a5699857e796d8f33ddee249cc9c2c23a8d32c2f4f2750f4"),
     Change("src/platform/windows/events.rs",
            "ad86330b2c3d26342ce8c45759a07c8ac57007fecedc7dd7bf861dfdfa2727c7",
            "c286ad09cdffc369f1da4d84e06901e894b90fb9764c8274e7e1e5236e681131"),
     Change("src/window.rs",
            "a5a00ce1a73887c5daac0b75d9d6ed744c656fcd56ddf2428ea734d27862b6ce",
            "4c16f488fef53fee94b7feaf79f9b5edc07079fdbf4212cd8b4461d9c3c7c78e")),
)
RESTORE = Patch(
    "restore", "15e83eccc35705488da0c66702031b8d6fd581d77a050ad141a8ea28c14a91c9",
    "resize the Windows renderer on restore to a different client area",
    (Change("src/platform/windows/events.rs",
            "c286ad09cdffc369f1da4d84e06901e894b90fb9764c8274e7e1e5236e681131",
            "c1a51d35f46db034d5bd31b84d0489b180ddcf8a353b48e8a8cda3632465dd28"),),
)
RECOVERY = Patch(
    "recovery", "55aeb83be622eb7e6ebacf650047d8a560fb24a0603be6acddad12ab7fdfeea3",
    "transfer rebuilt Windows graphics devices to live UI windows without synchronous messages "
    "and safely retry swap chain and render target creation after failures",
    (Change("src/platform/windows/direct_write.rs",
            "4fbe61aea2cacfee6004c434b4cd6258d0ae95bf39136e994e18532538332331",
            "fb1b46501ce58b21d069a8a23c070da61b11196497798b4da6166bea450215b9"),
     Change("src/platform/windows/directx_renderer.rs",
            "b4b10b48cd3c31c1fa1390ca7eeb70c2c184db59ce1aeb387ca06563b342b010",
            "931854a29bd057268472b4586f90a1397d106f81c08bb47df2c3b33aae7006ef"),
     Change("src/platform/windows/events.rs",
            "c1a51d35f46db034d5bd31b84d0489b180ddcf8a353b48e8a8cda3632465dd28",
            "98a4e5482287ea27581ee0a91c109238db39282ee0030915d2df506397f3e5ab"),
     Change("src/platform/windows/platform.rs",
            "7a6a10c06ff5cad8a5699857e796d8f33ddee249cc9c2c23a8d32c2f4f2750f4",
            "aa6a6e19237c4d0b475834ea66fc64dbf6a36dc884b304342e855a66f7c0add3"),
     Change("src/platform/windows/window.rs",
            "7a37a513f71ccd4c6804a1573e437559e1d7e4352496569602d54f5c592d5d00",
            "90796e985a75d3580dee21ee75cd7c13a80674cf34dc716dc13bd9915d0b5e27")),
)
DROP_RESULT = Patch(
    "drop-result", "5a24f2e0069740e9b369b638e785185be076df97f5bd53dfd5a3d8cecf3081a9",
    "return no Windows drop effect when the application rejects the submitted paths",
    (Change("src/platform/windows/window.rs",
            "90796e985a75d3580dee21ee75cd7c13a80674cf34dc716dc13bd9915d0b5e27",
            "455813ee582c9026fbee3f5e6b669d592f8cff25b4e23b61e4b8e60da5fb01bd"),),
)
TITLEBAR = Patch(
    "titlebar", "291936cbe9fb5cb7573c82dc85849a4320bb6042c45a2f28eddcaa0b1023cc7a",
    "hit-test the requested pointer position and preserve Windows non-client caption actions",
    (Change("src/platform.rs",
            "1e6697fec61afe99c91558aa0996d8035b9bf283192507974cfa95632678a316",
            "35073f85c947c97a34fcf4b1cd610723b602d7cc065741adbce50453d537dc50"),
     Change("src/platform/windows/window.rs",
            "455813ee582c9026fbee3f5e6b669d592f8cff25b4e23b61e4b8e60da5fb01bd",
            "ae6b92d679871b1f793ecde33873b9b937485f0f128d6a334e20b60a34c400a4"),
     Change("src/platform/test/window.rs",
            "d471077c9147a9ba7c527a78c71d129191a4fedf5807fab1ee07212b191e2962",
            "9d22b03feeb2f8fad20cf2892a80bc87c58a8d1bdcd39d89b7cdd2f21d2ae208"),
     Change("src/platform/linux/wayland/window.rs",
            "fc8f2b66158936df46f26b05af3eed0a064ceb231d971566451e17d709a50dce",
            "30de423e06797071f46e37ba7939bda0321586219e7f82417df746f7162aa8c5"),
     Change("src/platform/linux/x11/window.rs",
            "5fc415607c7b06c004d044ed39c62a89ac3a5fb3a0516c38315f8ce5bd2911fb",
            "7bd746a4e1714d8966c1ac57479123f12c0987313660879a153b86052f735bd0"),
     Change("src/platform/mac/window.rs",
            "c21da3de36159b51e62f02666b335359d5fff8c20ddf79c4fc9e3195047c3f35",
            "ce1e1caceeb984be57bc34ac98287d03f408d24e0887f69d3db4b7af0581585c"),
     Change("src/window.rs",
            "4c16f488fef53fee94b7feaf79f9b5edc07079fdbf4212cd8b4461d9c3c7c78e",
            "20f166c4263bafce0fb0395eda408469a178c1d9cdca3e22fab26a4545d8a27b"),
     Change("src/platform/windows/events.rs",
            "98a4e5482287ea27581ee0a91c109238db39282ee0030915d2df506397f3e5ab",
            "462136b2249b4677d8d4d067579e297423236e6f263452703ce78ed7f61fe952")),
)
IDLE = Patch(
    "idle", "7dded9b62b7360aff26f473cfecf2848a9318c760fc47eb4f32d1ff93e5630c8",
    "bound repeated Windows presentation of unchanged frames after the last input to 125 ms",
    (Change("src/window.rs",
            "20f166c4263bafce0fb0395eda408469a178c1d9cdca3e22fab26a4545d8a27b",
            "02461b595600a58c2a3e68c246c07bf52bcb6bf3c683388e2c67372162c97ff1"),),
)
# Only reviewed transitions may modify a previously patched file.
PREREQUISITES = {
    (IDLE, "src/window.rs"): TITLEBAR,
    (FRAMES, "src/window.rs"): DROP,
    (RESTORE, "src/platform/windows/events.rs"): FRAMES,
    (RECOVERY, "src/platform/windows/direct_write.rs"): DIRECTWRITE,
    (RECOVERY, "src/platform/windows/events.rs"): RESTORE,
    (RECOVERY, "src/platform/windows/platform.rs"): FRAMES,
    (RECOVERY, "src/platform/windows/window.rs"): DROP,
    (DROP_RESULT, "src/platform/windows/window.rs"): RECOVERY,
    (TITLEBAR, "src/platform.rs"): FRAMES,
    (TITLEBAR, "src/window.rs"): FRAMES,
    (TITLEBAR, "src/platform/windows/window.rs"): DROP_RESULT,
    (TITLEBAR, "src/platform/windows/events.rs"): RECOVERY,
}
WINDOWS = (D3D, DROP)
CJK_WINDOWS = (*WINDOWS, CJK)
DIRECTWRITE_WINDOWS = (*CJK_WINDOWS, DIRECTWRITE)
FRAME_WINDOWS = (*DIRECTWRITE_WINDOWS, FRAMES)
RESTORE_WINDOWS = (*FRAME_WINDOWS, RESTORE)
RECOVERY_WINDOWS = (*RESTORE_WINDOWS, RECOVERY)
DROP_RESULT_WINDOWS = (*RECOVERY_WINDOWS, DROP_RESULT)
TITLEBAR_WINDOWS = (*DROP_RESULT_WINDOWS, TITLEBAR)
PATCHES = (*TITLEBAR_WINDOWS, IDLE)
RELEASE_SETS = (WINDOWS, CJK_WINDOWS, DIRECTWRITE_WINDOWS, FRAME_WINDOWS,
                RESTORE_WINDOWS, RECOVERY_WINDOWS, DROP_RESULT_WINDOWS, TITLEBAR_WINDOWS, PATCHES)


def bundle_for(patches):
    # Old build receipts include the path-based override's digest. Keep that
    # spelling for replay, but bound the directory length for new patch sets.
    if len(patches) <= len(DROP_RESULT_WINDOWS):
        key = "-".join(p.sha256[:12] for p in patches)
    else:
        ordered = b"".join(bytes.fromhex(p.sha256) for p in patches)
        key = hashlib.sha256(ordered).hexdigest()[:32]
    return ROOT / "native/target" / ("qing-gpui-" + key)


BUNDLE = bundle_for(PATCHES)
CONFIG = BUNDLE / "gpui-override.toml"
SOURCE = BUNDLE / NAME


def check(condition, message):
    if not condition:
        raise ValueError("GPUI override: " + message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def locked_archive():
    from native_notices import crate_path

    manifest = tomllib.loads((ROOT / "native/Cargo.toml").read_text("utf-8"))
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text("utf-8"))
    crates = [p for p in lock["package"] if p["name"] == "gpui"]
    check(manifest["dependencies"]["gpui"]["version"] == "=" + VERSION and len(crates) == 1
          and crates[0].get("version") == VERSION and crates[0].get("checksum") == CRATE_SHA
          and crates[0].get("source") == "registry+https://github.com/rust-lang/crates.io-index",
          "review the version, license and Windows patches before changing the dependency")
    cache = (Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/cache").resolve()
    return crate_path(cache, ("gpui", VERSION), CRATE_SHA)


def upstream(archive):
    """Read regular files only. Never ask tar to materialize links or attributes."""
    raw = archive.read_bytes()
    check(sha(raw) == CRATE_SHA, "upstream archive hash differs")
    contents = {}
    names = set()
    with tarfile.open(fileobj=BytesIO(raw), mode="r:gz") as source:
        for member in source:
            path = member.name.removeprefix(NAME + "/")
            check(member.isfile() and path != member.name and path.casefold() not in names
                  and "\\" not in path and ":" not in path
                  and not any(part in ("", ".", "..") for part in path.split("/")),
                  f"unexpected upstream member {member.name!r}")
            contents[path] = source.extractfile(member).read()
            names.add(path.casefold())
    check(len(contents) == 183 and "LICENSE-APACHE" in contents and "Cargo.toml" in contents,
          "unexpected upstream files")
    return contents


def config_bytes(bundle):
    # For --config FILE, Cargo anchors relative paths one level above the
    # directory containing FILE. Keep the generated input machine-independent.
    return f'paths = ["{bundle.name}/{NAME}"]\n'.encode("utf-8")


def verified_patches(patches):
    check(patches, "no reviewed patches requested")
    plans = []
    paths = {}
    for patch in patches:
        check(patch in PATCHES and patch.path.resolve(strict=True) == patch.path, "unreviewed patch")
        raw = patch.path.read_bytes()
        check(sha(raw) == patch.sha256, f"unreviewed patch bytes for {patch.name}")
        for change in patch.changes:
            required = PREREQUISITES.get((patch, change.file))
            if required:
                check(paths.get(change.file) == (required, change.original),
                      f"{patch.name} requires {required.name} changes to {change.file}")
            else:
                check(change.file not in paths, f"overlapping modifications to {change.file}")
            paths[change.file] = (patch, change.modified)
        plans.append(raw)
    return plans


def patch_metadata(patch):
    return dict(patch=patch.path.relative_to(ROOT).as_posix(), patch_sha256=patch.sha256,
                changes=[dict(file=c.file, upstream_sha256=c.original, modified_sha256=c.modified)
                         for c in patch.changes])


def verify(bundle=None, *, archive=None, patches=PATCHES):
    bundle = bundle or bundle_for(patches)
    source = bundle / NAME
    check(bundle.resolve(strict=True) == bundle and source.resolve(strict=True) == source,
          "unexpected source location")
    config = bundle / CONFIG.name
    check(config.resolve(strict=True) == config and config.read_bytes() == config_bytes(bundle),
          "unexpected Cargo override config")
    check({p.name for p in bundle.iterdir()} == {NAME, config.name}, "unexpected bundle contents")
    verified_patches(patches)
    original = upstream(archive or locked_archive())
    expected = {name: sha(data) for name, data in original.items()}
    for patch in patches:
        for change in patch.changes:
            check(expected.get(change.file) == change.original, f"wrong upstream source {change.file}")
            expected[change.file] = change.modified
    seen = set()
    folders = {p.as_posix() for path in expected for p in Path(path).parents}
    for base, directories, files in os.walk(source, onerror=raise_error):
        for name in [*directories, *files]:
            path = Path(base) / name
            relative = path.relative_to(source).as_posix()
            check(path.resolve(strict=True) == path, f"unexpected redirected path {relative}")
            if name in directories:
                check(relative in folders, f"unreviewed directory {relative}")
            else:
                check(relative in expected and sha(path.read_bytes()) == expected[relative],
                      f"different or extra source {relative}")
                seen.add(relative)
    check(seen == expected.keys(), "missing source files")
    index = "".join(f"{expected[k]}  {k}\n" for k in sorted(expected))
    return dict(name=NAME, crate_sha256=CRATE_SHA, patches=[patch_metadata(p) for p in patches],
                license_sha256=expected["LICENSE-APACHE"], files=len(seen),
                tree_sha256=sha(index.encode("utf-8")), config_sha256=sha(config.read_bytes()))


def raise_error(error):
    raise error


def prepare(bundle=None, *, patches=PATCHES):
    """Publish a new verified tree atomically. Do not silently repair a stale tree."""
    archive = locked_archive()
    bundle = bundle or bundle_for(patches)
    plans = verified_patches(patches)
    if not bundle.exists():
        check(bundle.resolve() == bundle, "unexpected cache location")
        bundle.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=bundle.parent, prefix=".qing-gpui-") as scratch:
            temp = Path(scratch).resolve() / bundle.name
            source = temp / NAME
            for name, data in upstream(archive).items():
                destination = source / name
                destination.parent.mkdir(parents=True, exist_ok=True)
                with destination.open("xb") as out:
                    out.write(data)
            # Stop repository discovery at our temp directory. Neither the
            # worktree's index nor any user's Git/Cargo configuration is edited.
            env = {**os.environ, "GIT_CEILING_DIRECTORIES": str(temp)}
            for key in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"):
                env.pop(key, None)
            for patch, raw in zip(patches, plans, strict=True):
                subprocess.run(["git", "-c", "core.autocrlf=false", "apply", "--no-index",
                                "--whitespace=nowarn", "-"], cwd=source, env=env, input=raw, check=True)
                for change in patch.changes:
                    check(sha((source / change.file).read_bytes()) == change.modified,
                          f"wrong result after {patch.name} patch for {change.file}")
            (temp / CONFIG.name).write_bytes(config_bytes(bundle))
            verify(temp, archive=archive, patches=patches)
            temp.rename(bundle)
    return verify(bundle, archive=archive, patches=patches)


def check_graph(original, actual):
    marker = f"#gpui v{VERSION}"
    location = f"{marker} ({SOURCE})"
    check(location in actual and actual.replace(location, marker) == original,
          "wrong source, dependency graph or features in Cargo tree")


def notice():
    lines = [
        f"\nModified GPUI {VERSION} (Apache-2.0). Upstream license: "
        f"rust/{NAME}/LICENSE-APACHE in rust-notices.zip.",
        f"Original crate SHA-256: {CRATE_SHA}",
    ]
    for patch in PATCHES:
        lines.append(f"qing-zip changed GPUI to {patch.description}.")
        lines.append(f"Patch in the qing-zip source: {patch.path.relative_to(ROOT).as_posix()}")
        lines.append(f"Patch SHA-256: {patch.sha256}")
        for change in patch.changes:
            lines.append(f"Modified file: {change.file}")
            lines.append(f"File SHA-256 before this patch: {change.original}")
            lines.append(f"Modified file SHA-256: {change.modified}")
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    print(prepare())
    print("Verified Cargo override:", CONFIG.relative_to(ROOT).as_posix())
