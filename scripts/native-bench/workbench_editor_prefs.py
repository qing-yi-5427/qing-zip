"""External-editor settings on a private desktop, without a chooser or an editor launch."""
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path

import win32con as wc
import win32gui

from creation_controls import read_prefs, seed, settings
from host import environment
from workbench import Access, ROOT as PROJECT, launch, main, require, until
from workbench_focus_windows import Auxiliary, SYSTEM

PICK = "选择编辑器…"
RESET = "使用记事本"
SAVE = "保存编辑器"
SAVED = "已更新外部编辑器。"
READ_ONLY = "当前配置只读，无法更改外部编辑器。"
CURRENT = "编辑时使用归档成员的工作副本。"


def isolated(root):
    require(root.resolve().is_relative_to((PROJECT/"evidence").resolve()),
            "Set TEMP/TMP/TMPDIR to a private workspace evidence directory")
    profile = root/"profile"
    require(not profile.exists(), "Expected a new profile")
    env = environment(profile, False, {})
    require(env["QING_ZIP_ISOLATED"] == "1" and Path(env["LOCALAPPDATA"]) == profile/"local"
            and Path(env["TEMP"]) == profile/"temp", "Unexpected profile paths")
    return profile


def page(w, readonly=False):
    w.button("设置", Access.BUTTON)
    if readonly:
        w.wait_for("当前配置只读。此处的偏好调整仅在本次使用时生效。")
        w.wait_for("配置内容不完整（第 1 行，第 26 列）。原文件已保留。")
        w.absent("未能载入设置。已使用默认值，本次更改不会保存。")
        w.shot("01-read-only")
    w.wheel(6)
    w.wait_for("默认使用智能解压")
    w.absent("默认解压到原包所在目录")
    w.wheel(24)


@contextmanager
def editor(owner):
    # Multiple modeless windows have the same title. Bind only the new HWND
    # in the owner's private process and close exactly that clean window.
    app = owner.app
    previous = set(app.windows())
    owner.button("外部编辑器", Access.BUTTON)
    hwnd = app.hwnd(predicate=lambda h: h not in previous and win32gui.GetWindowText(h) == SYSTEM)
    app.check(hwnd)
    window = Auxiliary(owner, hwnd)
    window.wait_for("外部编辑器", Access.TAB)
    try:
        yield window
    except Exception as error:
        try:
            window.shot("failure-editor-" + str(hwnd))
            owner.record["editor_controls"] = [item.name for item in window.ax.snapshot()]
        except Exception as capture_error:
            error.add_note(f"Editor capture failed: {capture_error}")
        raise
    app.check(hwnd)
    win32gui.PostMessage(hwnd, wc.WM_CLOSE, 0, 0)
    until(lambda: set(app.windows()) == previous, "Unexpected window after closing editor")


def readonly(exe, root, out, result):
    profile = isolated(root)
    config = settings(profile)
    config.parent.mkdir(parents=True)
    damaged = b'{"schema":1,"preferences":'
    with config.open("xb") as stream:
        stream.write(damaged)
    with launch(exe, [], profile, out, result) as w:
        page(w, readonly=True)
        with editor(w) as tool:
            tool.wait_for(READ_ONLY)
            for control in (PICK, RESET, SAVE, SAVED):
                tool.absent(control)
            tool.shot("02-no-editor-writes")
    require(config.read_bytes() == damaged and not config.with_suffix(".lock").exists(),
            "Read-only profile was written or locked")
    result.update(settings_preserved=True, save_unavailable=True,
                  damaged_sha256=hashlib.sha256(damaged).hexdigest())


def shared(exe, root, out, result):
    profile = isolated(root)
    # Names only. No executables are created or selected. Only the empty
    # built-in choice can be submitted, so there is no EXE to open or probe.
    one, two = root/"初始编辑器.exe", root/"另一窗口.exe"
    seed(profile, editor=str(one), theme="light")
    config = settings(profile)
    with launch(exe, [], profile, out, result) as w:
        page(w)
        with editor(w) as observer, editor(w) as tool:
            for window in (observer, tool):
                window.wait_for(CURRENT)
                window.wait_for(RESET, Access.BUTTON)
            tool.button(RESET, Access.BUTTON)
            tool.wait_for("编辑器有未保存的更改。")
            tool.wait_for(SAVE, Access.BUTTON)
            require(read_prefs(profile)["editor"] == str(one), "Draft overwrote the profile")
            # Simulate another process's completed save after both snapshots.
            # Replace only the settings file created above, with no concurrent writer.
            update = json.loads(config.read_bytes())
            update["preferences"].update(editor=str(two), density="compact")
            payload = json.dumps(update, ensure_ascii=False).encode()
            replacement = config.with_suffix(".peer")
            with replacement.open("xb") as stream:
                stream.write(payload)
            replacement.replace(config)
            tool.button(SAVE, Access.BUTTON)
            tool.wait_for(f"其他窗口已将编辑器改为“{two}”。未保存本次选择，请核对后重试。")
            tool.wait_for(SAVE, Access.BUTTON)
            tool.absent(SAVED)
            require(config.read_bytes() == payload, "Stale editor choice overwrote a newer one")
            tool.shot("01-conflict")
            tool.button(SAVE, Access.BUTTON)
            tool.wait_for(SAVED)
            tool.absent(SAVE)
            require(read_prefs(profile)["editor"] == "", "Success before persistence")
            tool.shot("02-confirmed")
            observer.absent(RESET)
            observer.wait_for(PICK, Access.BUTTON)
            observer.wait_for(CURRENT)
            observer.absent(SAVE)
            observer.shot("03-observer")
    with launch(exe, [], profile, out, result) as w:
        page(w)
        with editor(w) as tool:
            tool.wait_for(CURRENT)
            tool.wait_for(PICK, Access.BUTTON)
            tool.absent(RESET)
            tool.absent(SAVE)
            tool.shot("04-restarted")
    saved = read_prefs(profile)
    require(saved["editor"] == "" and saved["density"] == "compact"
            and saved["theme"] == "light", "Saved editor or unrelated preference changed")
    require(not one.exists() and not two.exists(), "Unexpected editor file")
    result.update(stale_snapshot_rejected=True, peer_write="simulated", windows=2,
                  observer_updated=True, verified_restart=True, unrelated_preserved=True)


if __name__ == "__main__":
    raise SystemExit(main({"readonly": readonly, "shared": shared}))
