"""Build a measured CLI package variant from the exact release source tree.

Experimental, never installed. Both targets use the release configuration and
locked qzip-rs dependencies. No GUI, switch to another runtime or command relay.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tomllib

import cli_variants as shared
from host import digest, require

DLL = "qing_zip_cli.dll"
PIN = "QING_ZIP_CLI_SHA256"
TEMPLATE = Path(__file__).resolve().with_name("component-src")
FILES = ("Cargo.toml", "src/lib.rs", "src/main.rs")


def template(path):
    return TEMPLATE / (path + ".in" if path == "Cargo.toml" else path)


def inputs():
    return {path: digest(template(path)) for path in FILES}


def check_sources(root):
    folder = root / "component"
    files = {p.relative_to(folder).as_posix(): digest(p)
             for p in folder.rglob("*") if p.is_file()}
    require(set(files) == set(FILES) | {"Cargo.lock"} and
            all(files[k] == h for k, h in inputs().items()), "Changed CLI variant sources")
    return files


def locked_packages(root):
    def packages(folder):
        return tomllib.loads((folder / "Cargo.lock").read_text("utf-8"))["package"]
    expected = packages(root / "src/qzip-rs")
    actual = packages(root / "component")
    added = [p for p in actual if p not in expected]
    require(len(added) == 1 and added[0]["name"] == "qing-zip-cli-component"
            and "source" not in added[0] and [p for p in actual if p != added[0]] == expected,
            "Unexpected dependency or changed package lock")
    return added[0]


def cargo(root, dest, kind, name, output, pin=None):
    folder = root / "component"
    target = root / "target"
    role = ["--lib"] if kind == "cdylib" else ["--bin", "qzip"]
    command = ["cargo", "--config", "native/release.toml", "build",
               "--target", shared.TARGET, "--target-dir", str(target),
               "--release", "--locked", "--offline", "-j", "6",
               "--message-format=json-render-diagnostics", "--manifest-path",
               str(folder / "Cargo.toml"), *role]
    env = os.environ.copy()
    if pin:
        env[PIN] = pin
    messages, log = dest / (name + ".jsonl"), dest / (name + ".log")
    with messages.open("xb") as out, log.open("xb") as err:
        subprocess.run(command, cwd=root / "src", env=env, stdout=out, stderr=err, check=True)
    events = [json.loads(line) for line in messages.read_bytes().splitlines()]
    item, = [r for r in events if r["reason"] == "compiler-artifact" and
             r["target"]["name"] == name and r["target"]["kind"] == [kind]]
    profile = item["profile"]
    binary = target / shared.TARGET / "release" / output
    require(events[-1] == {"reason": "build-finished", "success": True}
            and str(binary) in item["filenames"] and not item["features"] and not item["fresh"]
            and profile["opt_level"] == "3" and not profile["debug_assertions"] and not profile["test"]
            and Path(item["manifest_path"]) == folder / "Cargo.toml", "Unexpected output")
    result = dest / output
    with binary.open("rb") as src, result.open("xb") as dst:
        shutil.copyfileobj(src, dst)
    info = shared.image_info(result)
    require(digest(binary) == info["sha256"], "Changed image")
    return info, dict(name=name, package=item["package_id"], profile=profile, pin=pin, command=command,
                      events=digest(messages), log=digest(log))


def verify(root, plan):
    dest = root / "builds/component"
    receipt = shared.read(dest / "variant.json")
    require(receipt["name"] == "component" and receipt["source_plan"] == digest(root / "plan.json")
            and receipt["manifest"] == plan["receipt_sha256"] and receipt["builder"] == digest(Path(__file__))
            and receipt["sources"] == check_sources(root)
            and receipt["package"] == locked_packages(root)
            and receipt["package"]["version"] == plan["cli_version"], "Variant changed")
    for name, key, filename in (("qing_zip_cli", "library", DLL), ("qzip", "image", "qzip.exe")):
        item = receipt["build"][key]
        require(item["name"] == name and item["log"] == digest(dest / (name + ".log"))
                and item["events"] == digest(dest / (name + ".jsonl"))
                and item["pin"] == (receipt["library"]["sha256"] if key == "image" else None)
                and receipt[key] == shared.image_info(dest / filename), "Different component")
    return dest / "qzip.exe", receipt


def build(root):
    plan = shared.confirm(root)
    require(not any(k.startswith("CARGO_PROFILE_") or k in (
        PIN, "CARGO_BUILD_RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTC",
        "CARGO_BUILD_RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER")
        for k, v in os.environ.items() if v), "Unreviewed build overrides")
    dest = root / "builds/component"
    dest.mkdir(parents=True, exist_ok=False)
    folder = root / "component"
    folder.mkdir()
    initial = digest(Path(__file__))
    for name in FILES:
        path = folder / name
        path.parent.mkdir(exist_ok=True)
        with path.open("xb") as out:
            out.write(template(name).read_bytes())
    shutil.copyfile(root / "src/qzip-rs/Cargo.lock", folder / "Cargo.lock")
    # Resolve only the local package and check the entire graph against the
    # engine lock before compiling anything.
    subprocess.run(["cargo", "tree", "--offline", "--manifest-path", str(folder / "Cargo.toml"),
                    "--target", shared.TARGET], cwd=root / "src", stdout=subprocess.DEVNULL, check=True)
    package = locked_packages(root)
    require(package["version"] == plan["cli_version"], "Different engine and interface versions")
    files, start = check_sources(root), shared.stamp()
    library, core = cargo(root, dest, "cdylib", "qing_zip_cli", DLL)
    image, console = cargo(root, dest, "bin", "qzip", "qzip.exe", library["sha256"])
    require(core["package"] == console["package"] and shared.confirm(root) == plan
            and digest(root / "target" / shared.TARGET / "release" / DLL) == library["sha256"],
            "Different build inputs")
    record = dict(name="component", image=image, library=library, package=package,
                  started=start, finished=shared.stamp(), manifest=plan["receipt_sha256"],
                  sources=files, build=dict(library=core, image=console),
                  source_plan=digest(root / "plan.json"), builder=initial)
    shared.save(dest / "variant.json", record)
    require(verify(root, plan)[1] == record, "Variant receipt")
    print("Component CLI and library:", image["sha256"], library["sha256"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    build(shared.check_root(parser.parse_args().root))
