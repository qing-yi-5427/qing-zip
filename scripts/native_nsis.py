"""Offline identity checks for NSIS inputs and embedded bootstrap resources."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import zipfile

from native_build import ROOT, sha

EMBEDDED = {
    "$PLUGINSDIR/modern-wizard.bmp": "Contrib/Graphics/Wizard/win.bmp",
    **{f"$PLUGINSDIR/{name}.dll": f"Plugins/x86-unicode/{name}.dll"
       for name in ("System", "nsDialogs", "nsExec")},
}
REVIEWED = {"makensis.exe", "Bin/makensis.exe", "Bin/zlib1.dll", "COPYING",
            "Contrib/Graphics/Checks/modern.bmp", "Stubs/lzma_solid-x86-unicode", *EMBEDDED.values()}


def distributions():
    records = json.loads((ROOT / "scripts/native-nsis.json").read_text(encoding="utf-8"))
    for version, record in records.items():
        files = record["files"]
        if (not re.fullmatch(r"v3\.\d+(?:\.\d+)?", version) or set(files) != REVIEWED
                or not all(re.fullmatch(r"[0-9a-f]{64}", d) for d in (record["sha256"], *files.values()))):
            raise ValueError(f"Invalid NSIS distribution record for {version}")
    return records


def checked_version(tool):
    """Check the wrapper and the actual compiler before even asking for /VERSION."""
    root = tool.parent
    digest = sha(tool)
    for version, record in distributions().items():
        if digest != record["files"]["makensis.exe"]:
            continue
        for name, expected in record["files"].items():
            path = root / name
            if not path.is_file() or path.resolve() != path or sha(path) != expected:
                raise ValueError(f"Missing or changed NSIS {version} input: {name}")
        return version
    raise ValueError("Use a reviewed official NSIS ZIP listed in scripts/native-nsis.json")


def check_embedded(contents, version):
    files = distributions()[version]["files"]
    for name, source in EMBEDDED.items():
        if contents.get(name) != files[source]:
            raise ValueError(f"Embedded NSIS resource differs from {version}: {name}")


def check_archive(path):
    """Review a local upstream ZIP without extracting or executing its contents."""
    digest = sha(path)
    for version, record in distributions().items():
        if record["sha256"] != digest:
            continue
        with zipfile.ZipFile(path) as archive:
            for name, expected in record["files"].items():
                member = f"nsis-{version[1:]}/{name}"
                if (archive.namelist().count(member) != 1 or
                        hashlib.sha256(archive.read(member)).hexdigest() != expected):
                    raise ValueError(f"Unexpected NSIS ZIP member: {member}")
        return version
    raise ValueError("Unrecognized NSIS ZIP checksum")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", nargs="+", type=Path)
    for archive in parser.parse_args().archives:
        print(check_archive(archive), "verified distribution ZIP and", len(REVIEWED), "inputs")
