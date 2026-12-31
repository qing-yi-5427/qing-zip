"""Opt-in Windows integration test. Only a private desktop, no capture or tracing.

Exercise the guarded launcher with real pywin32 types. Intercept its CreateProcess
call in this test interpreter and force a newly created non-interactive desktop.
No additional parameter or mode is exposed on the real visible host.
"""
from __future__ import annotations

import argparse
import ctypes
import json
import threading
from pathlib import Path
from unittest.mock import patch
import uuid

import win32con
import win32gui
import win32process
import win32service

from host import user, require, temporary_data, digest
from inputs import WindowInput
from passive import check_window, initial, scrolled
from passive_scroll import build, prepare, fixture, ROOT
from presents import scroll
from visible_host import bounded_window, QuietSession


def exercise(exe, archive, profile, quiet, row):
    name = "QzReview" + uuid.uuid4().hex
    desktop = win32service.CreateDesktop(name, 0, 0x00ff, None)
    launch = win32process.CreateProcess
    enumerate_thread = win32gui.EnumThreadWindows

    def private_thread_windows(tid, visit, parameter):
        # EnumThreadWindows only sees windows on the calling thread's desktop.
        # Join only the fresh helper thread, never change the input desktop.
        complete = []

        def invoke():
            try:
                if not user.SetThreadDesktop(int(desktop)):
                    raise ctypes.WinError(ctypes.get_last_error())
                enumerate_thread(tid, visit, parameter)
                complete.append(None)
            except BaseException as error:
                complete.append(error)

        worker = threading.Thread(target=invoke)
        worker.start()
        worker.join()
        require(len(complete) == 1, "Missing thread enumeration")
        if complete[0] is not None:
            raise complete[0]

    def private_process(path, args, pa, ta, inherit, flags, env, cwd, startup):
        require(path == str(exe) and cwd == str(profile) and not inherit and
                flags & win32con.CREATE_SUSPENDED and
                startup.dwFlags & win32con.STARTF_USESHOWWINDOW and
                startup.wShowWindow == win32con.SW_SHOWNOACTIVATE and
                env.get("QING_ZIP_ISOLATED") == env.get("QING_ZIP_BENCH_NOACTIVATE") == "1",
                "Unexpected process flags")
        startup.lpDesktop = name
        require(desktop and startup.lpDesktop == name, "Private desktop required")
        return launch(path, args, pa, ta, inherit, flags, env, cwd, startup)

    try:
        with (patch.object(win32process, "CreateProcess", private_process),
              patch.object(win32gui, "EnumThreadWindows", private_thread_windows),
              bounded_window(exe, archive, profile, row, quiet) as app):
            # GetGUIThreadInfo must run against the same private desktop.
            app.desktop = desktop
            hwnd = app.hwnd(4)
            owner = win32process.GetWindowThreadProcessId(hwnd)
            row["identity_shape"] = type(owner).__name__
            require(tuple(owner) == (app.tid, app.pid), "Wrong window owner")
            row["before"] = check_window(app, hwnd)
            access = initial(app, hwnd)
            scroll(WindowInput(app, hwnd), 60, 4)
            row["first_after"] = scrolled(access)
            row["after"] = check_window(app, hwnd)
    finally:
        if not user.CloseDesktop(desktop.Detach()):
            raise ctypes.WinError(ctypes.get_last_error())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--sha256", required=True, help="Audited packaging receipt")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    output = args.out.resolve()
    require(output.is_relative_to(ROOT / "evidence") and not output.exists(),
            "Use a fresh local evidence directory")
    candidate = args.candidate.resolve(strict=True)
    receipt = build(candidate, False)
    require(receipt["build_json_sha256"] == args.sha256, "Different Release")
    row = {"supervisor": {}}
    data = dict(build=receipt, scope="Private host contract only. No timing claim.",
                complete=False, observation=row, script=digest(Path(__file__)),
                host=digest(Path(__file__).with_name("visible_host.py")))
    output.mkdir(parents=True, exist_ok=False)
    try:
        with temporary_data() as root:
            exe = prepare(root, candidate, receipt, False)
            archive = fixture(root, "large")
            data["archive_sha256"] = digest(archive)
            exercise(exe, archive, root / "profile", QuietSession(), row)
            require(digest(archive) == data["archive_sha256"], "Archive changed")
        require(build(candidate, False) == receipt and row["supervisor"]["checks"] > 0 and
                not row["supervisor"]["guard_tripped"], "Missing supervised close")
        data["complete"] = True
        print(row["identity_shape"], row["first_after"], row["supervisor"],
              row["exit"], row["children_after_grace"])
    except BaseException as error:
        data["error"] = repr(error)
        raise
    finally:
        (output / "contract.json").write_text(json.dumps(data, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
