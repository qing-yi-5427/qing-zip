"""One offline, same-version deployment simulation. No distributed program runs.

From the checkout run python -I -B -X utf8 scripts/native/same-version/rehearse.py run-01.
A fresh run name is required. Only the pinned repository 7-Zip and one exact
Cargo test are launched. This is injected I/O failure, not crash recovery.
"""
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import zipfile

HOME = Path(__file__).resolve().parent
ROOT = HOME.parents[2]
SOURCE = ROOT / "scripts/native-deploy"
TEST = "tests::simulation::same_version::ab23_to_ab25"
VERSION = "0.20.0"
TARGET = "x86_64-pc-windows-msvc"
PINS = {
    "ab23": ("0b54ae68a535f74acdbb4a4dec5996a83778d9dabae34576e23566d28d6df24e",
             "b65ec44b0b63187725c64eb9fd0fd5d77918b04c"),
    "ab25": ("21629f47e67ca86902a204a088e44aa058cebe58751a570344bd286b312912f3",
             "fd0e3a2e18ac898e88dbde84035763efb44722d2"),
}
READER = {
    "7z.exe": "dc0493429fe28136fcb177a0e77c9875cbb3b0bff5f2f8eeba4df302e98cef76",
    "7z.dll": "500db9eb17f3c21b729ba41dd02ecfe1823da05028c7e4ba129084cc74cc364e",
}
STEM = f"qing-zip-{VERSION}"
GUI, REMOVE, NOTES = "qing-zip.exe", "Uninstall.exe", "licenses/THIRD-PARTY-NOTICES.txt"


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def sha(path):
    require(path.is_file() and path.resolve(strict=True) == path, "Unexpected file " + path.name)
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def manifest(directory):
    return {p.relative_to(directory).as_posix(): sha(p)
            for p in sorted(directory.rglob("*")) if p.is_file()}


def inputs():
    files = [SOURCE / n for n in ("Cargo.toml", "Cargo.lock", "legacy-0.18.0.sha256")]
    files += list(sorted((SOURCE / "src").glob("*.rs")))
    files += [ROOT / "scripts/native-payload.txt"]
    return {p.relative_to(ROOT).as_posix(): sha(p) for p in files}


def verify_reader():
    folder = ROOT / "runtime/7zip"
    require({n: sha(folder / n) for n in READER} == READER, "Reader pin mismatch")
    return folder / "7z.exe"


def load(tag, sources):
    digest, commit = PINS[tag]
    directory = ROOT / "dist" / ("ab-workbench-" + tag[2:])
    path = directory / "build.json"
    raw = path.read_bytes()
    require(hashlib.sha256(raw).hexdigest() == digest, "Build pin mismatch " + tag)
    build = json.loads(raw)
    require(build["version"] == VERSION and build["target"] == TARGET
            and build["dirty"] is False and build["start_commit"] == build["end_commit"] == commit,
            "Unexpected release metadata")
    require(all(build["inputs"][name] == value for name, value in sources.items()),
            "Deployment source mismatch")
    require(all(build["files"]["runtime/7zip/" + name] == value for name, value in READER.items()),
            "Reader differs from distribution inventory")
    layout = (ROOT / "scripts/native-payload.txt").read_text("utf-8").splitlines()
    require(len(layout) == 66 and sorted(layout) == sorted(build["files"]), "Wrong payload layout")
    require(build["nsis"]["deployment_helper"]["sha256"] ==
            build["nsis_extras"]["$PLUGINSDIR/qing-deploy.exe"], "Deployment helper mismatch")
    for suffix in ("-setup.exe", "-portable.zip"):
        asset = directory / (STEM + suffix)
        digest = sha(asset)
        require(build["artifacts"][asset.name] == {"sha256": digest, "bytes": asset.stat().st_size}
                and asset.with_name(asset.name + ".sha256").read_text("ascii").split()
                == [digest, asset.name], "Bad input " + asset.name)
    with zipfile.ZipFile(directory / (STEM + "-portable.zip")) as archive:
        require(archive.namelist() == sorted(layout), "Portable names mismatch")
        for name, expected in build["files"].items():
            with archive.open(name) as stream:
                require(hashlib.file_digest(stream, "sha256").hexdigest() == expected, name)
    return build


def unpack(path, destination, env):
    reader = verify_reader()
    require(not destination.exists() and destination.parent.resolve() == destination.parent,
            "Expected fresh private extraction path")
    subprocess.run([reader, "x", "-y", "-bso0", "-bsp0", f"-o{destination}", "--", path],
                   cwd=destination.parent, env=env, stdin=subprocess.DEVNULL,
                   timeout=180, check=True, creationflags=subprocess.CREATE_NO_WINDOW)
    verify_reader()
    return manifest(destination)


def prepare_package(tag, build, private, env):
    source = ROOT / "dist" / ("ab-workbench-" + tag[2:]) / (STEM + "-setup.exe")
    require(sha(source) == build["artifacts"][source.name]["sha256"], "Setup changed")
    base = private / tag
    extras = dict(build["nsis_extras"])
    files = {**build["files"], REMOVE: extras.pop(REMOVE)}
    expected = {**extras, **{"$PLUGINSDIR/payload/" + k: v for k, v in files.items()}}
    require(unpack(source, base, env) == expected, "Different setup payload")
    require(unpack(base / "$PLUGINSDIR/payload" / REMOVE, private / (tag + "-nested"), env)
            == extras, "Different nested helper or resources")
    with (private / (tag + ".sha256")).open("x", encoding="utf-8") as out:
        out.writelines(f"{digest}  {name}\n" for name, digest in sorted(files.items()))
    return files


def cargo_cache(destination):
    # Copy exactly the locked sparse-index entries and verified crate bytes.
    # Cargo has no reason or permission to update a shared registry cache.
    key = "index.crates.io-1949cf8c6b5b557f"
    source = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo") / "registry"
    cache = destination / "registry"
    src, dst = source / "index" / key, cache / "index" / key
    dst.mkdir(parents=True)
    shutil.copyfile(src / "config.json", dst / "config.json")
    (cache / "cache" / key).mkdir(parents=True)
    for package in tomllib.loads((SOURCE / "Cargo.lock").read_text("utf-8"))["package"]:
        name = package["name"]
        if name == "qing-deploy":
            continue
        require(package["source"] == "registry+https://github.com/rust-lang/crates.io-index",
                "Unexpected Cargo source")
        prefix = name[:2] + "/" + name[2:4] if len(name) > 3 else "3/" + name[0]
        index = Path(".cache") / prefix / name
        (dst / index).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src / index, dst / index)
        crate = Path("cache") / key / f"{name}-{package['version']}.crate"
        shutil.copyfile(source / crate, cache / crate)
        require(sha(cache / crate) == package["checksum"], "Crate mismatch " + name)


def patch_once(text, before, after):
    require(text.count(before) == 1, "Unexpected isolated source " + before)
    return text.replace(before, after)


def copy_sources(destination, sources):
    for name, digest in sources.items():
        target = destination / Path(name).relative_to("scripts")
        target.parent.mkdir(exist_ok=True, parents=True)
        shutil.copyfile(ROOT / name, target)
        require(sha(target) == digest, name)
    crate = destination / "native-deploy"
    src = crate / "src"
    for name in ("intercept.rs", "same_version.rs"):
        shutil.copyfile(HOME / name, src / name)
    # Compile out the real entry points and all registry reads/writes. The
    # deployment algorithms, ordinary file operations and rollback stay intact.
    main = src / "main.rs"
    body = patch_once(main.read_text("utf-8"), "mod files;",
                      '#[cfg(not(test))] compile_error!("test-only copy");\n'
                      '#[path = "files.rs"] mod disk;\n#[path = "intercept.rs"] mod files;')
    for fun in ("fn run(", "fn main("):
        body = patch_once(body, fun, "#[cfg(not(test))]\n" + fun)
    main.write_text(body, encoding="utf-8")
    registry = src / "registration.rs"
    body = registry.read_text("utf-8")
    for fun in ("fn read(", "pub fn snapshot(", "fn change(", "pub fn replace("):
        body = patch_once(body, fun, "#[cfg(not(test))]\n" + fun)
    registry.write_text(body, encoding="utf-8")
    with (src / "simulation.rs").open("a", encoding="utf-8") as out:
        out.write('\n#[path = "same_version.rs"]\nmod same_version;\n')
    return crate / "Cargo.toml"


def expected_traces():
    backups = [GUI, REMOVE, NOTES]
    puts = [REMOVE, NOTES, GUI]
    forward = (["stage|" + n for n in puts] + ["backup|" + n for n in backups]
               + ["publish|" + n for n in puts])
    result = {"baseline": []}
    for i, fail in enumerate(forward + ["record|write", "record|readback"]):
        completed = forward[:i]
        undos = [s.replace("publish|", "withdraw|").replace("backup|", "restore|")
                 for s in reversed(completed) if not s.startswith("stage|")]
        result[fail] = forward[:i + 1] + undos
    repair = ["stage|" + GUI, "publish|" + GUI]
    result.update({"retry": forward, "old-check": [], "old-remove": [], "missing-check": [],
                   "repair-publish-fault": repair, "repair": repair, "current-check": [],
                   "idempotent": []})
    return result


def run(out, work, report):
    checked = inputs()
    builds = {tag: load(tag, checked) for tag in PINS}
    report.update(inputs=checked, reader=READER, versions={
        tag: dict(build_sha256=PINS[tag][0], commit=b["start_commit"], version=b["version"],
                  setup=b["artifacts"][STEM + "-setup.exe"], portable=b["artifacts"][STEM + "-portable.zip"],
                  extras=b["nsis_extras"]) for tag, b in builds.items()})
    private = work / "ordinary"
    private.mkdir()
    cache, target = work / "cargo-home", work / "target"
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(
        ("QING_", "CARGO_", "RUSTFLAGS", "RUSTC_", "RUSTDOCFLAGS"))}
    env.update({k: str(private) for k in ("TMP", "TEMP", "TMPDIR", "APPDATA", "LOCALAPPDATA")})
    env.update(QING_SAME_VERSION=str(private), QING_ZIP_ISOLATED="1", CARGO_NET_OFFLINE="true",
               CARGO_INCREMENTAL="0", CARGO_HOME=str(cache), CARGO_TARGET_DIR=str(target))
    cargo_cache(cache)
    path = copy_sources(work / "copy", checked)
    report["copy"] = manifest(work / "copy")
    files = {tag: prepare_package(tag, build, private, env) for tag, build in builds.items()}
    report["files"] = files
    old, new = files["ab23"], files["ab25"]
    changed = sorted(k for k, v in old.items() if new.get(k) != v)
    require(old.keys() == new.keys() and changed == sorted([GUI, REMOVE, NOTES]), "Unexpected delta")
    report.update(changed=changed, unchanged=len(old)-len(changed), changed_slot="NativePackageFiles")
    args = ["cargo", "test", "--offline", "--locked", "--release", "-j", "2",
            "--target", TARGET, "--target-dir", str(target), "--manifest-path", str(path),
            "--bin", "qing-deploy", "--", "--ignored", "--exact", TEST, "--test-threads=1"]
    report["cargo"] = args
    with (out / "cargo.log").open("xb") as log:
        result = subprocess.run(args, env=env, cwd=out, stdin=subprocess.DEVNULL,
                                stdout=log, stderr=subprocess.STDOUT, timeout=360)
    report.update(exit_code=result.returncode, log_sha256=sha(out / "cargo.log"))
    result.check_returncode()
    log = (out / "cargo.log").read_text("utf-8", errors="replace")
    require("running 1 test" in log and f"test {TEST} ... ok" in log
            and "test result: ok. 1 passed; 0 failed" in log, "Missing exact test result")
    traces = {}
    shutil.copyfile(private / "checks.tsv", out / "checks.tsv")
    for line in (out / "checks.tsv").read_text("utf-8").splitlines():
        label, actions = line.split("\t")
        require(label not in traces, "Duplicate check")
        traces[label] = actions.split(";") if actions else []
    report.update(traces=traces, trace_sha256=sha(out / "checks.tsv"))
    require(list(traces.items()) == list(expected_traces().items()), "Incorrect forward or rollback trail")
    for tag in files:
        require(manifest(private / tag / "$PLUGINSDIR/payload") == files[tag], "Input mutated")
        require(load(tag, checked) == builds[tag], "Package changed")
    require(not any(private.glob("qing-deploy-fixture-*")), "Fixture not retired")
    require(manifest(work / "copy") == report["copy"] and checked == inputs(), "Source changed")
    report.update(upgrade_faults={"stage": 3, "backup": 3, "publish": 3,
                                  "record_write": 1, "readback_after_write": 1},
                  repair_publish_faults=1, sentinels=4, preserved_after_every_case=True,
                  old_uninstaller_check_and_remove="refused", current_check="passed",
                  idempotent_retry="no payload changes", status="passed")


def main():
    require(len(sys.argv) == 2 and re.fullmatch(r"run-[0-9]{2}", sys.argv[1]), "Use run-NN")
    require(sys.platform == "win32" and HOME == ROOT / "scripts/native/same-version"
            and Path.cwd().resolve() == ROOT, "Run from the Windows checkout")
    out = ROOT / "evidence" / "same-ab23-ab25" / sys.argv[1]
    require(out.resolve() == out and not out.exists(), "Use a fresh local run directory")
    out.mkdir(parents=True)
    require(out.resolve(strict=True) == out, "Unexpected output path")
    report = dict(status="failed", started=datetime.now(timezone.utc).isoformat(),
                  scope="Ordinary files and in-memory installer entries. No distribution executable, "
                        "integration, machine registration, process termination or power loss test.",
                  harness={n: sha(HOME / n) for n in ("rehearse.py", "intercept.rs", "same_version.rs")})
    try:
        with tempfile.TemporaryDirectory(prefix="trial-", dir=out) as trial:
            run(out, Path(trial), report)
    finally:
        report["finished"] = datetime.now(timezone.utc).isoformat()
        with (out / "receipt.json").open("x", encoding="utf-8") as stream:
            json.dump(report, stream, ensure_ascii=False, indent=2)
    print(report["status"], len(report["traces"]), "observations")


if __name__ == "__main__":
    main()
