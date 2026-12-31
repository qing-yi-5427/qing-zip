"""Verify native CLI candidates and exchange only the two owned test images."""
from __future__ import annotations

from contextlib import contextmanager
from pathlib import Path
import shutil
import tempfile

from benchmark import binding
import cli_variants as builder
import cli_component as component
from host import digest, require
from native_images import CURRENT

NAMES = ("release", "component", *builder.PROFILES)
SLOTS = ("slot-a", "slot-b")
ROLES = ("baseline", "candidate")


def candidate(root, plan, name):
    require(name in NAMES, "Unknown CLI variant")
    if name == "component":
        return component.verify(root, plan)
    original = plan["release"]
    official = Path(original["path"])
    if name == "release":
        return official, dict(name=name, image=builder.image_info(official),
                              source_plan=digest(root / "plan.json"))
    folder = root / "builds" / name
    exe = folder / "qzip.exe"
    receipt = builder.read(folder / "variant.json")
    require(receipt["name"] == name and receipt["builder_sha256"] == digest(Path(builder.__file__))
            and receipt["source_plan"] == digest(root / "plan.json")
            and receipt["artifacts_sha256"] == digest(folder / "artifacts.jsonl")
            and receipt["log_sha256"] == digest(folder / "compiler.log"),
            "Variant receipt or build inputs changed")
    require(receipt["config"] == builder.override(name)
            and receipt["config"] == ((folder / "profile.toml").read_text(encoding="utf8")
                                      if name != "base" else "")
            and receipt["profile"]["opt_level"] == builder.PROFILES[name].get("qzip", "3")
            and receipt["package_id"].endswith(("#" + plan["cli_version"], "@" + plan["cli_version"])),
            "CLI build settings or package version changed")
    require(builder.image_info(exe) == receipt["image"], "CLI image changed")
    return exe, receipt


def check(slot, expected):
    require(slot.resolve(strict=True) == slot, "Test slot changed")
    actual = binding(slot / "qzip.exe", gui=False)
    require(actual["package"] == expected and actual["sha256"] == expected["qzip.exe"],
            "Unexpected CLI runtime or worker")
    return actual


def copy(source, destination):
    require(source.resolve(strict=True) == source, "Redirected package file")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with source.open("rb") as src, destination.open("xb") as dst:
        shutil.copyfileobj(src, dst, 1024*1024)


def stage(area, plan, images):
    """Clone the verified file list. No link, installer or profile is shared."""
    release = plan["release"]
    origin = Path(release["path"]).parent
    for slot, image in zip(SLOTS, images, strict=True):
        directory = area / slot
        directory.mkdir()
        for name in release["package"]:
            part = Path(name)
            require(not part.is_absolute() and ".." not in part.parts and ":" not in name,
                    "Unexpected package member")
            copy(image if name == "qzip.exe" else origin / part, directory / part)


def package(pinned, receipt):
    CURRENT.check(pinned)
    expected = {**pinned, CURRENT.cli: receipt["image"]["sha256"]}
    require(component.DLL not in expected and
            ("library" in receipt) == (receipt["name"] == "component"), "Unexpected CLI component")
    if receipt["name"] == "component":
        library = receipt["library"]["sha256"]
        require(receipt["build"]["image"]["pin"] == library, "Launcher pin differs")
        expected[component.DLL] = library
    return expected


def exchange(area, before, expected):
    """Use the same two absolute paths. Refuse to overwrite a third file."""
    a, b = (area / slot / "qzip.exe" for slot in SLOTS)
    holding = area / "holding.exe"
    require(area.resolve(strict=True) == area and a.resolve(strict=True).parent.parent == area
            and b.resolve(strict=True).parent.parent == area and not holding.exists()
            and [digest(a), digest(b)] == before, "Changed CLI before exchange")
    # Keep the reference slot byte-for-byte identical to the native release.
    # The extra library follows its console, never a different package.
    libraries = [exe.with_name(component.DLL) for exe in (a, b)]
    pins = [files.get(component.DLL) for files in expected]
    for file, pin in zip(libraries, pins, strict=True):
        require(file.resolve() == file and file.parent.parent == area and
                (digest(file) == pin if pin else not file.exists()), "Changed component")
    if pins[0] != pins[1]:
        require(pins.count(None) == 1, "Only one extra library per slot")
        empty = pins.index(None)
        libraries[1 - empty].rename(libraries[empty])
    a.rename(holding)
    b.rename(a)
    holding.rename(b)
    require([digest(a), digest(b)] == before[::-1], "Exchange did not preserve CLI bytes")


@contextmanager
def staged(root, plan, candidates):
    require(Path(tempfile.gettempdir()).resolve() == root.parent, "Unexpected test temporary area")
    with tempfile.TemporaryDirectory(prefix="cli-cross-", dir=root) as tmp:
        area = Path(tmp).resolve()
        require(area.parent == root, "Unexpected test package root")
        stage(area, plan, [path for path, _ in candidates])
        expected = [package(plan["release"]["package"], receipt) for _, receipt in candidates]
        for slot, (exe, receipt) in zip(SLOTS, candidates, strict=True):
            if receipt["name"] == "component":
                copy(exe.with_name(component.DLL), area / slot / component.DLL)
        yield area, expected


def placements(area, expected, leg):
    require(leg in (0, 1), "Unexpected crossover leg")
    slots = SLOTS if not leg else SLOTS[::-1]
    return {role: check(area / slot, package)
            for role, slot, package in zip(ROLES, slots, expected, strict=True)}


def validate_layout(data):
    """Recheck recorded paths and role assignments even after copies are gone."""
    require(len(data["legs"]) == len(data["names"]) == len(data["candidates"]) == 2
            and [c["name"] for c in data["candidates"]] == data["names"]
            and all(n in NAMES for n in data["names"]), "Incomplete variant pair")
    CURRENT.check(data["pinned"])
    first = data["legs"][0]["builds"]["baseline"]
    home = Path(first["path"]).parent.parent
    require(home.name.startswith("cli-cross-") and home.parent.name == "cli-variants",
            "Unrecognized crossover directory")
    for i, leg in enumerate(data["legs"]):
        assignments = SLOTS if not i else SLOTS[::-1]
        require(leg["index"] == i and tuple(leg["builds"]) == ROLES, "Unexpected leg order")
        for role, slot, candidate in zip(ROLES, assignments, data["candidates"], strict=True):
            record = leg["builds"][role]
            image = candidate["image"]["sha256"]
            require(record["sha256"] == image
                    and record["package"] == package(data["pinned"], candidate)
                    and Path(record["path"]) == home / slot / "qzip.exe",
                    "Different CLI image, slot or runtime")
        if data["mode"] == "check":
            require(not leg["warmups"] and not leg["trials"] and not data["rounds"],
                    "Offline check contains timings")
