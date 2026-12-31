"""Apply limits to a deep extraction draft and check what survives a restart.

Only ordinary test ZIPs and dedicated private Desktop workflows. A nested
payload distinguishes a successful one-off override from the saved depth.
"""
from functools import partial

import win32con as wc
import win32gui

from creation_controls import read_prefs, seed
from workbench import Access, ROOT, archive, launch, main, require, same_tree, until
from workbench_extract_preferences import LIMITS, SAVE
from workbench_many_results import put, stamps
from workbench_output import edit
from workbench_scope import DEEP, roomy


def saved(profile):
    return read_prefs(profile)["deepLimits"]


def options(w, depth, submit="应用"):
    w.wait_for("深度解压限制")
    w.wait_for("预留空间 GiB", Access.EDIT)
    w.wait_for("恢复目录", Access.EDIT)
    edit(w, "最大深度", str(depth), "00")
    w.shot("01-limits")
    w.button(submit, Access.BUTTON)
    w.absent("最大深度")


def exercise(mode, exe, root, out, result):
    require(root.resolve(strict=True) == root and root.name.startswith("qing-native-")
            and root.is_relative_to((ROOT / "evidence").resolve()) and not any(root.iterdir()),
            "Use a new private evidence directory")
    source, profile, stage, dest = root / "deck.zip", root / "profile", root / "scratch", root / "deck"
    stage.mkdir()
    defaults = dict(depth=1, archives=27, files=150,
                    reserve_bytes=(1 << 29) + 19, bytes=(1 << 22) + 53, recovery_directory=str(stage))
    seed(profile, sameFolder=True, deepExtract=False, reduceMotion=True, openAfter=False,
         closeAfter=False, overwrite="rename", deepLimits=defaults)
    payload = b"Files inside second.zip should only be published by deep extraction."
    inner = archive({"letter.txt": payload})
    original = {"second.zip": inner, "peer.txt": b"archive sibling"}
    put(source, archive(original))
    before = stamps([source])
    expected_depth = 3 if mode in {"success", "settings"} else 1
    expected = None

    def unchanged():
        current = saved(profile)
        require(all(current.get(k) == v for k, v in defaults.items()), "Early preference mutation")
        require(not current.get("dedicated_output"), "Persisted per-job output flag")

    with launch(exe, [source], profile, out, result) as w:
        w.wait_for("peer.txt", Access.ENTRY)
        roomy(w)
        if mode == "settings":
            w.button("设置", Access.BUTTON)
            # Locate the settings row inside the scrollable body, above the
            # fixed footer, even on a 1024 x 720 hosted work area.
            for _ in range(8):
                row = w.wait_for("深度解压限制", Access.BUTTON)
                if row.rect[3] <= win32gui.GetClientRect(w.hwnd)[3] - 42 * w.input.scale:
                    break
                w.wheel(2, x=440, y=300)
            w.button("深度解压限制", Access.BUTTON)
            w.wait_for("保存为默认限制，后续快捷深度解压也会使用。")
            options(w, 3, "保存")
            until(lambda: saved(profile)["depth"] == 3, "Global limits were not saved")
        else:
            w.button("解压方式", Access.BUTTON)
            w.button("整包深度解压…", Access.MENU)
            w.wait_for(LIMITS, Access.BUTTON)
            w.button(LIMITS)
            options(w, 3)
            w.wait_for("解压", Access.BUTTON)
            unchanged()
            # Discarding a later edit must restore the earlier draft.
            w.button(LIMITS)
            edit(w, "最大深度", "1", "00")
            w.key(wc.VK_ESCAPE)
            w.wait_for("解压", Access.BUTTON)
            unchanged()
            if mode == "cancel":
                w.key(wc.VK_ESCAPE)
                w.wait_for("peer.txt", Access.ENTRY)
                w.absent(LIMITS)
            else:
                if mode == "once":
                    w.button("完成选项")
                    w.button(SAVE)
                if mode == "ordinary":
                    w.button(DEEP)
                    w.absent(LIMITS)
                    expected = original
                else:
                    expected = {"letter.txt": payload, "peer.txt": original["peer.txt"]}
                w.shot("02-review")
                w.button("解压", Access.BUTTON)
                if mode == "ordinary":
                    until(lambda: same_tree(dest, expected), "Unexpected ordinary output")
                else:
                    until(lambda: any(i.role == Access.BUTTON and
                                      i.name.startswith("深度解压  ·  deck.zip") and
                                      i.name.endswith("已完成") for i in w.ax.snapshot()),
                          "One-off depth did not reach the inner archive", 35)
                    if mode == "success":
                        until(lambda: saved(profile)["depth"] == 3,
                              "Did not remember the submitted limits")
                if mode != "success":
                    unchanged()
            w.shot("03-result")

    def verify():
        prefs = read_prefs(profile)
        limits = prefs["deepLimits"]
        require(all(limits.get(k) == v for k, v in (defaults | {"depth": expected_depth}).items()),
                "Persisted wrong depth, fractional budget or recovery directory")
        require(not limits.get("dedicated_output") and
                prefs["deepExtract"] == (mode == "success"), "Unexpected permanent default")
        require(stamps([source]) == before, "The input archive changed")
        if expected is None:
            require(not dest.exists() and not list(stage.iterdir()), "Unrequested output")
        else:
            paths = [p for p in dest.rglob("*") if p.is_file()]
            require(len(paths) == len(expected) and
                    {p.name: p.read_bytes() for p in paths} == expected, "Wrong bytes or members")
        require(set(root.iterdir()) == ({source, profile, stage} | ({dest} if expected else set())),
                "Unexpected file outside the chosen output")
        return limits

    stable = verify()
    with launch(exe, [source], profile, out, result) as w:
        w.wait_for("peer.txt", Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        if mode == "success":
            w.wait_for(LIMITS, Access.BUTTON)
        else:
            w.wait_for(DEEP)
            w.absent(LIMITS)
        w.shot("04-reopened")
        w.key(wc.VK_ESCAPE)
    require(verify() == stable, "Restart changed saved limits")
    result.update(new_depth=expected_depth, expanded=mode in {"success", "once"},
                  unchanged_source=True, verified_outputs=sorted(expected or {}),
                  restart=True, per_job_flag_not_saved=True)


CASES = {name: partial(exercise, name)
         for name in ("cancel", "once", "success", "ordinary", "settings")}

if __name__ == "__main__":
    raise SystemExit(main(CASES))
