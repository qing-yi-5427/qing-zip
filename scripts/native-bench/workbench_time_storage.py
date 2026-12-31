"""Compare normal archive timestamps to fixed, explicit 7-Zip inputs.

The only inputs are temporary ordinary text files. SFX is always treated
as data, never executed. Leave creation of OS timestamps to the filesystem.
"""
from functools import partial
import os
import subprocess

from creation_controls import begin, choose, click, complete, current, read_prefs
from creation_reader import checked_reader, exact_output, reader, split_metadata, verify_timestamp
from host import digest, environment
from workbench import ROOT, TEXT, launch, main, require
from workbench_formats import SUFFIXES, decode


FIELDS = ("修改时间", "创建时间", "访问时间")
TIMES = ("Modified", "Created", "Accessed")
FLAGS = ("tm", "tc", "ta")
OPTIONS = {
    "default": (None, None, None),
    "all": (True, True, True),
    "only_modified": (True, False, False),
    "none": (False, False, False),
}
DISPLAY = {None: "默认", True: "保存", False: "不保存"}


def metadata(exe, root, target, kind):
    listing = reader(exe, root, target, ["l", "-slt", "-sccUTF-8", "-bsp0", "-t" + kind])
    _, rows = split_metadata(listing.decode("utf-8-sig"))
    require(len(rows) == 1 and rows[0]["Path"] == "dates.txt", "Unexpected member names")
    return {key: rows[0].get(key, "") for key in TIMES}


def reference(exe, root, source, kind, options, latest):
    directory = root / "reference"
    directory.mkdir()
    reference_file = directory / ("reference." + kind)
    flags = [f"-m{flag}=" + ("on" if value else "off")
             for flag, value in zip(FLAGS, options, strict=True) if value is not None]
    if latest:
        flags.append("-stl")
    tool = checked_reader(exe, False)
    subprocess.run([tool, "a", "-t" + kind, "-mx=5", "-mmt=2", *flags, "--",
                    reference_file, source], cwd=root, stdin=subprocess.DEVNULL, capture_output=True,
                   env=environment(root / "reference-profile", False, {}),
                   timeout=30, creationflags=subprocess.CREATE_NO_WINDOW, check=True)
    return metadata(exe, root, reference_file, kind), reference_file.stat().st_mtime_ns


def dates(fmt, policy, exe, root, out, result):
    require(root.name.startswith("qing-native-") and root == root.resolve()
            and root.is_relative_to((ROOT / "evidence").resolve()) and not any(root.iterdir()),
            "Use a fresh isolated directory")
    source, profile = root / "dates.txt", root / "profile"
    with source.open("xb") as stream:
        stream.write(TEXT)
    fixed = (1_609_603_200_000_000_000, 1_641_081_600_000_000_000)
    options = OPTIONS[policy]
    latest = policy == "all"
    kind = "7z" if fmt == "sfx" else fmt
    os.utime(source, ns=fixed)
    expected, reference_mtime = reference(exe, root, source, kind, options, latest)
    os.utime(source, ns=fixed)
    before = source.stat()
    result.update(format=fmt, policy=policy, expected=expected, reference_mtime=reference_mtime)
    with launch(exe, ["--compress-files", source], profile, out, result) as w:
        begin(w, shell=True)
        if current(w, "格式") != fmt.upper():
            choose(w, "格式", fmt.upper())
        for label, value in zip(FIELDS, options, strict=True):
            require(current(w, label) == "默认", "Fresh profile did not use default time settings")
            if value is not None:
                choose(w, label, DISPLAY[value])
        require(current(w, "压缩包时间") == "默认", "Unexpected initial archive time")
        if latest:
            choose(w, "压缩包时间", "取来源中的最新时间")
            click(w, "保留来源访问时间")
        w.shot("01-options")
        complete(w)
        w.shot("02-created")
    after = source.stat()
    require(before.st_ino == after.st_ino and before.st_mtime_ns == after.st_mtime_ns,
            "Source replaced or changed")
    target = exact_output(root, SUFFIXES[fmt])
    resulting = target.stat().st_mtime_ns
    if latest:
        require(after.st_atime_ns == before.st_atime_ns, "Preserved source access time changed")
        require(resulting == reference_mtime == before.st_mtime_ns, "Latest time did not match")
    else:
        require(resulting != before.st_mtime_ns, "Default was treated as latest")
    actual = metadata(exe, root, target, kind)
    result.update(observed=actual, archive_mtime=resulting,
                  source_access=[before.st_atime_ns, after.st_atime_ns])
    require(expected == actual, f"Timestamp mismatch {actual} expected {expected}")
    if options[0]:
        verify_timestamp(actual["Modified"], before.st_mtime_ns)
    if latest:
        verify_timestamp(actual["Created"], getattr(before, "st_birthtime_ns", before.st_ctime_ns))
        verify_timestamp(actual["Accessed"], before.st_atime_ns)
    frozen = digest(target)
    require(decode(exe, root, target, source.name, fmt, result) == TEXT == source.read_bytes()
            and digest(target) == frozen, "Content or archive changed")
    choices = read_prefs(profile).get("compressionTimes", {})
    saved = {"oa-store-" + t: "" if value is None else str(value).lower()
             for t, value in zip(("mtime", "ctime", "atime"), options, strict=True)}
    saved.update({"oa-archive-time": "latest" if latest else "", "oa-preserve-atime": latest})
    require(choices == saved, f"Options changed after closing the window {choices}")
    result.update(archive_sha256=frozen, saved=choices, content_verified=True)


CASES = {fmt + "_" + policy: partial(dates, fmt, policy)
         for fmt in ("zip", "7z", "sfx") for policy in OPTIONS}


if __name__ == "__main__":
    raise SystemExit(main(CASES))
