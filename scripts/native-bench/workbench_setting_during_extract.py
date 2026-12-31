"""E02. Changing settings during extraction must override older task defaults.

The application must still report the specific extraction as active after
the new setting is on disk. A missed overlap is a failed precondition.
The fixture has no collisions. Neither run opens the output folder.
"""
from functools import partial
from pathlib import Path
import re

import win32con as wc
from creation_controls import read_prefs, seed
from workbench import Access, hosted_scratch, launch, main, require, until
from workbench_extract_preferences import at, roomy, start
from workbench_parallel import digest, payload, running_pack


ROOT = Path(__file__).resolve().parents[2]


def state(profile):
    prefs = read_prefs(profile)
    return {key: prefs.get(key) for key in
            ("sameFolder", "overwrite", "openAfter", "closeAfter", "deepExtract")}


def check_sheet(w, base, expected, shot):
    w.button("解压到", Access.BUTTON)
    w.wait_for("同名文件 " + ("为新文件改名" if expected["overwrite"] == "rename" else "停止并提示"))
    at(w, base / "sample" if expected["sameFolder"] else base)
    w.shot(shot)
    w.key(wc.VK_ESCAPE)
    w.absent("保存到")


def exercise(choice, exe, root, out, result):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve().is_relative_to((ROOT / "evidence").resolve()),
            "Use an independent G: workspace evidence TEMP")
    archive, count, before = running_pack(root, "sample", 8700, 26100)
    target, profile = root / "delivery", root / "profile"
    require(not target.exists() and not profile.exists() and not (root / "sample").exists(),
            "Fixture is not new")
    initial = dict(sameFolder=True, overwrite="error", openAfter=False, closeAfter=False,
                   deepExtract=False)
    expected = dict(initial)
    if choice == "overwrite":
        label = "自动改名"
        expected["overwrite"] = "rename"
    else:
        label = "默认使用智能解压"
        expected["sameFolder"] = False
    seed(profile, **initial, reduceMotion=True, status=True, theme="light")
    prefix = "智能解压  ·  sample.zip  ·  "
    result.update(source_sha256=before, entries=count, expected=expected)

    def running(w):
        # Read the exact workbench status button. A generic progress bar
        # or a completed task in the recent list is not evidence of overlap.
        return next((item.name for item in w.ax.snapshot() if item.role == Access.BUTTON
                     and item.name.startswith(prefix)
                     and re.fullmatch(r"(?:进行中|[0-9]{1,3}%)", item.name[len(prefix):])), None)

    with launch(exe, [archive], profile, out, result) as w:
        w.wait_for("sample-00000.txt", Access.ENTRY)
        roomy(w)
        start(w, target, root / "sample")
        w.wait_for("同名文件 停止并提示")
        w.button("完成选项")
        w.wait_for("记住解压方式和完成选项")
        w.shot("01-accepted")
        require(state(profile) == initial, "Unexpected initial preferences")
        # Subsequent steps independently wait on the control or receipt.
        w.functional_delay = 0
        w.button("解压", Access.BUTTON)
        w.absent("保存到")
        w.button("设置", Access.BUTTON)
        result["before_edit"] = running(w)
        require(result["before_edit"], "Extraction settled before Settings opened")
        w.button(label)
        until(lambda: state(profile) == expected, "Setting not saved")
        result["after_edit"] = running(w)
        require(result["after_edit"], "No active extraction after saving the explicit choice")
        # A stale accessibility frame alone is insufficient. The full output
        # must not yet have appeared in this newly created destination.
        folder = target / "sample"
        result["visible_at_save"] = sum(1 for _ in folder.iterdir()) if folder.is_dir() else 0
        require(result["visible_at_save"] < count, "All files were already present at save")
        w.shot("02-during", 0)
        until(lambda: any(i.role == Access.BUTTON and i.name == prefix + "已完成"
                          for i in w.ax.snapshot()), "No full extraction receipt", 120)
        result["after_finish"] = state(profile)
        w.shot("03-finished")
        require(result["after_finish"] == expected, "Old defaults replaced the new setting")
        w.button(archive.name, Access.TAB)
        w.wait_for("sample-00000.txt", Access.ENTRY)
        check_sheet(w, target, expected, "04-session")

    result["after_close"] = state(profile)
    require(result["after_close"] == expected, "Settings changed on close")
    with launch(exe, [archive], profile, out, result) as w:
        w.wait_for("sample-00000.txt", Access.ENTRY)
        roomy(w)
        check_sheet(w, root, expected, "05-restart")
    require(state(profile) == expected and digest(archive) == before,
            "Source or settings changed on restart")
    folder = target / "sample"
    require(not (root / "sample").exists() and list(target.iterdir()) == [folder]
            and len(list(folder.iterdir())) == count, "Unexpected output layout")
    for index in range(count):
        require((folder / f"sample-{index:05}.txt").read_bytes() == payload("sample", index),
                f"Incorrect payload {index}")
    result.update(verified=count, tab_destination_retained=True, reset_on_restart=True)


if __name__ == "__main__":
    raise SystemExit(main({name: partial(exercise, name) for name in ("overwrite", "smart")}))
