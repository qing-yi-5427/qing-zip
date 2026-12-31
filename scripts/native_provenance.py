"""Tie a reusable native Release to the Cargo artifacts and reviewed source inputs."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import subprocess

import native_gpui as gpui
from native_build import BIN, IMAGES, ROOT, TARGET, TARGET_ROOT, audit_images, check_build_paths, distribution_env, check_hardening, sha


RECEIPTS = TARGET_ROOT / "provenance"
SOURCES = ("Cargo.toml", "Cargo.lock", "native/Cargo.toml",
           "native/src", "native/artwork", "native/release.toml", "native/build.rs",
           "native/resources.rs", "native/windows.manifest", "native-model/src",
           "qzip-gui/src", "qzip-rs/src", "qzip-rs/native", "qzip-rs/vendor", "qzip-rs/build.rs",
           "scripts/native_gpui.py", "scripts/native_provenance.py", "scripts/native_build.py",
           "scripts/build-native.py",
           *(f"{directory}/{file}" for directory in ("native-model", "qzip-gui", "qzip-rs")
             for file in ("Cargo.toml", "Cargo.lock")))
ARTIFACTS = {
    "qzip": ("qzip-rs/Cargo.toml", "src/main.rs"),
    "qzip-worker": ("qzip-rs/Cargo.toml", "src/worker_main.rs"),
    "qing-zip": ("native/Cargo.toml", "src/main.rs"),
    "gpui": ((gpui.SOURCE / "Cargo.toml").relative_to(ROOT).as_posix(), "src/gpui.rs"),
}


def source_snapshot():
    """Include worktree edits and untracked source files. No reliance on HEAD alone."""
    files = []
    for item in SOURCES:
        path = ROOT / item
        if path.is_dir():
            files.extend(p for p in path.rglob("*") if p.is_file())
        else:
            files.append(path)
    index = hashlib.sha256()
    for path in sorted(files):
        if path.resolve(strict=True) != path:
            raise ValueError(f"Unexpected build input location {path}")
        index.update(f"{sha(path)}  {path.relative_to(ROOT).as_posix()}\n".encode("utf-8"))
    return dict(files=len(files), sha256=index.hexdigest())


def check_artifacts(raw, *, gui):
    """Use Cargo's compiler output to check what was actually selected, including fresh cache hits."""
    required = {"gpui", "qing-zip"} if gui else {"qzip", "qzip-worker"}
    seen = {}
    finished = False
    for line in raw.splitlines():
        event = json.loads(line)
        if finished:
            raise ValueError("Unexpected Cargo output after build-finished")
        if event["reason"] == "build-finished":
            if event.get("success") is not True:
                raise ValueError("Cargo reported an unsuccessful build-finished")
            finished = True
            continue
        if event["reason"] != "compiler-artifact":
            continue
        target = event["target"]
        name = target["name"]
        if name not in ARTIFACTS:
            continue
        manifest, source = ARTIFACTS[name]
        profile = event["profile"]
        expected = ROOT / manifest
        if (name not in required or name in seen or Path(event["manifest_path"]) != expected
                or Path(target["src_path"]) != expected.parent / source
                or profile["opt_level"] != "3" or profile["debug_assertions"] is not False
                or profile["test"] is not False):
            raise ValueError(f"Unexpected Release artifact or source for {name}")
        exe = event["executable"]
        if name == "gpui":
            libraries = [Path(f) for f in event["filenames"] if f.endswith(".rlib")]
            if (target["kind"] != ["lib"] or exe is not None or len(libraries) != 1
                    or libraries[0].parent != BIN / "deps" or not libraries[0].name.startswith("libgpui-")):
                raise ValueError(
                    f"Unexpected GPUI library artifact: kind={target['kind']!r}, "
                    f"executable={exe is not None}, rlibs={len(libraries)}, "
                    f"expected_parent={[p.parent == BIN / 'deps' for p in libraries]}, "
                    f"filenames={[Path(f).name for f in event['filenames']]}")
        elif target["kind"] != ["bin"] or not exe or Path(exe) != BIN / (name + ".exe"):
            raise ValueError(f"Unexpected executable for {name}")
        seen[name] = manifest
    if not finished or required != seen.keys():
        raise ValueError("Missing Cargo Release artifacts or build-finished")
    return seen


def identity():
    return dict(schema=2, target=TARGET, rustflags=check_hardening(),
                gpui=gpui.verify(), sources=source_snapshot(),
                manifests={name: fields[0] for name, fields in ARTIFACTS.items()},
                images={name: sha(BIN / name) for name in IMAGES})


def checked_receipt(data, *, create=False, directory=RECEIPTS):
    body = (json.dumps(data, sort_keys=True, indent=2) + "\n").encode("utf-8")
    digest = hashlib.sha256(body).hexdigest()
    path = directory / (digest + ".json")
    if path.resolve() != path:
        raise ValueError("Unexpected provenance receipt location")
    if create and not path.exists():
        directory.mkdir(parents=True, exist_ok=True)
        with path.open("xb") as out:
            out.write(body)
    if not path.is_file() or path.read_bytes() != body:
        raise ValueError("No matching native build receipt. Run build-native.py --build-only first.")
    return {**data, "receipt_sha256": digest}


def compile_or_reuse(commands, *, reuse):
    if reuse:
        return checked_receipt(identity())
    check_hardening()
    source, override = source_snapshot(), gpui.verify()
    observed = {}
    for command in commands:
        output = subprocess.check_output(command, cwd=ROOT, env=distribution_env())
        observed.update(check_artifacts(output, gui="native/Cargo.toml" in command))
    audit_images(BIN)
    for name in IMAGES:
        check_build_paths(BIN / name)
    current = identity()
    if current["manifests"] != observed:
        raise ValueError("Compiler messages did not identify all required Cargo artifacts")
    if current["gpui"] != override or current["sources"] != source:
        raise ValueError("Native build inputs changed during compilation. Re-run with stable sources.")
    return checked_receipt(current, create=True)


def verify_unchanged(receipt):
    if checked_receipt(identity()) != receipt:
        raise ValueError("Native binary provenance changed during packaging")
