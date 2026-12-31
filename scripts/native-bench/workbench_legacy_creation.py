"""Apply the 0.18 preset schema and overlap two independent creation sheets.

The private profile is seeded after the legacy import boundary. These tests
exercise the editor, task, ZIP output and preference writer, not LevelDB.
"""
from datetime import datetime
from functools import partial
import os
import time
import zipfile

import win32con as wc

from creation_controls import begin, choose, click, complete, current, read_prefs, seed
from creation_reader import exact_output, zip_evidence
from workbench import Access, ROOT, TEXT, launch, main, require, until
from workbench_settings_race import peer


DEFAULTS = {"oa-store-mtime": "", "oa-store-ctime": "", "oa-store-atime": "",
            "oa-archive-time": "", "oa-preserve-atime": False}
LATEST = "取来源中的最新时间"
MODIFIED = 1_641_081_600_000_000_000
ZIP_EPOCH = (1980, 1, 1, 0, 0, 0)


def fresh(root):
    require(root.name.startswith("qing-native-") and root == root.resolve()
            and root.is_relative_to((ROOT / "evidence").resolve()) and not any(root.iterdir()),
            "Expected a new private test directory")
    return root / "profile"


def sample(root, label):
    folder = root / label
    folder.mkdir()
    path = folder / (label + ".txt")
    data = (label + "\n").encode() + TEXT * 96
    with path.open("xb") as stream:
        stream.write(data)
    os.utime(path, ns=(MODIFIED, MODIFIED))
    return path, data, path.stat().st_ino


def check_output(exe, root, source, *, store=False, latest=False, keep_member_time=True):
    path, data, identity = source
    target = exact_output(path.parent, ".zip")
    require(target.resolve() == target and path.resolve() == path, "Unexpected output location")
    proof = zip_evidence(exe, root, target, "Store" if store else "Deflate", path, data)
    with zipfile.ZipFile(target) as archive:
        member = archive.getinfo(path.name)
        expected = datetime.fromtimestamp(MODIFIED // 1_000_000_000).timetuple()[:6]
        require(member.date_time == (expected if keep_member_time else ZIP_EPOCH),
                f"Unexpected DOS time for {path.name}: {member.date_time}")
    stamp = target.stat().st_mtime_ns
    stat = path.stat()
    if latest:
        require(stamp == MODIFIED, f"Latest source time not applied to {target.name}")
    else:
        # Windows file creation time is unaffected by the fixture's os.utime.
        # Allow coarse timestamps when bounding the default write time.
        birth = getattr(stat, "st_birthtime_ns", stat.st_ctime_ns)
        require(birth - 2_000_000_000 <= stamp <= time.time_ns() + 2_000_000_000,
                f"Unexpected default time for {target.name}: {stamp}")
    require(stat.st_ino == identity and stat.st_mtime_ns == MODIFIED, "Input replaced or changed")
    proof.update(member_time=member.date_time, archive_mtime=stamp, input_mtime=stat.st_mtime_ns)
    return proof


def time_controls(w, times):
    expected = ("不保存" if times["oa-store-mtime"] == "false" else "默认",
                LATEST if times["oa-archive-time"] == "latest" else "默认")
    actual = (current(w, "修改时间"), current(w, "压缩包时间"))
    require(actual == expected, f"Expected time controls {expected}, got {actual}")


def restart(exe, profile, out, result, expected):
    require(read_prefs(profile)["compressionTimes"] == expected, "Choices lost at shutdown")
    with launch(exe, [], profile, out, result) as w:
        begin(w)
        time_controls(w, expected)
        w.shot("07-reopened")
        w.key(wc.VK_ESCAPE)
    saved = read_prefs(profile)["compressionTimes"]
    require(saved == expected, "Reopening the sheet changed the stored choices")
    result.update(reopened=True, saved=saved)


def preset(exe, root, out, result, *, level, old_time=False):
    profile = fresh(root)
    source = sample(root, "legacy")
    initial = DEFAULTS.copy()
    record = dict(name="legacy", format="zip", level=level, levelVersion=2)
    # Basic presets lacked 'parameters' altogether. Advanced presets used
    # 'default' for the archive timestamp even when all other fields were auto.
    if old_time:
        initial["oa-archive-time"] = "latest"
        record["parameters"] = {"method": "", "oa-archive-time": "default", "oa-test-after": True}
    seed(profile, profiles=[record], compressionTimes=initial)
    with launch(exe, [], profile, out, result) as w:
        begin(w, source[0])
        time_controls(w, initial)
        if not old_time:
            choose(w, "方法", "Deflate" if level == 0 else "Store")
            if level == 0:
                choose(w, "压缩级别", 9)
            require(current(w, "压缩级别") == ("9" if level == 0 else "0"), "Wrong initial level")
        choose(w, "套用预设", "legacy")
        w.shot("01-before")
        click(w, "应用当前预设", Access.BUTTON)
        w.wait_for("套用压缩预设")
        w.button("应用", Access.BUTTON)
        w.wait_for("开始压缩", Access.BUTTON)
        values = [current(w, key) for key in ("格式", "方法", "压缩级别")]
        result.update(applied=values, preset=record)
        w.shot("02-applied")
        require(values == ["ZIP", "Store" if level == 0 else "自动", str(level)],
                f"Preset retained previous draft controls: {values}")
        time_controls(w, DEFAULTS)
        complete(w)
        w.shot("03-created")
    result["zip"] = check_output(exe, root, source, store=level == 0)
    restart(exe, profile, out, result, DEFAULTS)
    saved = read_prefs(profile)["profiles"]
    require(saved == [{"parameters": {}, **record}], "Applying the preset changed its stored parameters")


def shared(exe, root, out, result, *, shell_first):
    profile = fresh(root)
    inputs = {name: sample(root, name) for name in ("shell", "workspace")}
    seed(profile, compressionTimes=DEFAULTS)
    expected = DEFAULTS.copy()
    changes = {"shell": {"oa-archive-time": "latest"}, "workspace": {"oa-store-mtime": "false"}}
    order = ["shell", "workspace"] if shell_first else ["workspace", "shell"]
    result.update(order=order, snapshots=[])
    with launch(exe, ["--compress-files", inputs["shell"][0]], profile, out, result) as shell:
        begin(shell, shell=True)
        with peer(shell, root, result) as workspace:
            begin(workspace, inputs["workspace"][0])
            windows = {"shell": shell, "workspace": workspace}
            for w in windows.values():
                time_controls(w, DEFAULTS)
            choose(shell, "压缩包时间", LATEST)
            choose(workspace, "修改时间", "不保存")
            require(read_prefs(profile)["compressionTimes"] == DEFAULTS, "Draft changed settings")
            for i, name in enumerate(order):
                w = windows[name]
                # The other sheet must keep its own frozen choices, even when
                # persisting this one must merge both edits into the defaults.
                time_controls(w, DEFAULTS | changes[name])
                w.shot(f"0{2*i+1}-{name}-draft")
                complete(w)
                w.shot(f"0{2*i+2}-{name}-result")
                expected.update(changes[name])
                until(lambda: read_prefs(profile)["compressionTimes"] == expected,
                      f"Unrelated time choices overwritten after {name}")
                result["snapshots"].append(expected.copy())
    result["shell_zip"] = check_output(exe, root, inputs["shell"], latest=True)
    result["workspace_zip"] = check_output(exe, root, inputs["workspace"], keep_member_time=False)
    restart(exe, profile, out, result, expected)


CASES = {
    "basic_store": partial(preset, level=0),
    "basic_max": partial(preset, level=9),
    "archive_default": partial(preset, level=5, old_time=True),
    "shell_first": partial(shared, shell_first=True),
    "workspace_first": partial(shared, shell_first=False),
}


if __name__ == "__main__":
    raise SystemExit(main(CASES))
