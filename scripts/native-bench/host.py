"""Non-activating Windows desktop for measuring an owned qing-zip process.

Requires Python 3.11+, pywin32, websockets and Pillow. This is not a security
sandbox. Only launch trusted portable builds with ordinary disposable inputs.
"""
from __future__ import annotations

import ctypes as c
import hashlib
from ctypes import wintypes as w
from contextlib import contextmanager
from dataclasses import dataclass
import os
from pathlib import Path
import runpy
import struct
import subprocess
import tempfile
import time
import uuid

import win32api
import win32con
import win32event
import win32gui
import win32job
import win32process
import win32service
import pywintypes

SCRIPTS = Path(__file__).resolve().parents[1]
LEGACY = runpy.run_path(str(SCRIPTS / "compare-slim-desktop.py"))
digest = LEGACY["digest"]
require = LEGACY["require"]
ms = LEGACY["ms"]
user = c.WinDLL("user32", use_last_error=True)
user.CloseDesktop.argtypes = (w.HANDLE,)
user.CloseDesktop.restype = w.BOOL
user.GetDpiForWindow.argtypes = (w.HWND,)
user.GetDpiForWindow.restype = w.UINT
user.PrintWindow.argtypes = (w.HWND, w.HDC, w.UINT)
user.PrintWindow.restype = w.BOOL
user.SetThreadDpiAwarenessContext.argtypes = (w.HANDLE,)
user.SetThreadDpiAwarenessContext.restype = w.HANDLE
gdi = c.WinDLL("gdi32", use_last_error=True)
gdi.CreateDIBSection.argtypes = (w.HDC, w.LPCVOID, w.UINT, c.POINTER(w.LPVOID), w.HANDLE, w.DWORD)
gdi.CreateDIBSection.restype = w.HANDLE


@contextmanager
def dpi_aware():
    """Use physical pixel coordinates on this driver thread only."""
    previous = user.SetThreadDpiAwarenessContext(-4)
    if not previous:
        raise c.WinError(c.get_last_error())
    try:
        yield
    finally:
        user.SetThreadDpiAwarenessContext(previous)


def display_modes():
    modes = []
    with dpi_aware():
        for handle, _, _ in win32api.EnumDisplayMonitors():
            info = win32api.GetMonitorInfo(handle)
            mode = win32api.EnumDisplaySettings(info["Device"], -1)
            modes.append(dict(info, hz=mode.DisplayFrequency,
                              physical=[mode.PelsWidth, mode.PelsHeight],
                              rotation=mode.DisplayOrientation))
    return modes


def functional_capture(app, hwnd):
    """Check only settled UI screenshots. Never retry or filter timed samples."""
    rejected = []
    for attempt in range(3):
        image = app.capture(hwnd)
        width, height = image.size
        # PrintWindow can succeed with most of the title bar still zeroed.
        # Ignore the nonclient edge. Dark themes have nonzero channels too.
        if width < 96 or height < 96 or image.crop((12, 10, width - 12, 36)).getbbox():
            return image, rejected
        rejected.append(hashlib.sha256(image.tobytes()).hexdigest())
        if attempt < 2:
            time.sleep(.15)
    raise RuntimeError(f"Three captures with black header bands: {rejected}")


def environment(profile: Path, webview: bool, extra_env):
    marker = profile / ".qing-bench"
    if profile.exists() and any(profile.iterdir()):
        require(marker.is_file() and marker.read_bytes() == b"isolated-v1",
                "Existing profile was not created by this driver")
    else:
        profile.mkdir(parents=True, exist_ok=True)
        marker.write_bytes(b"isolated-v1")
    env = {k: v for k, v in os.environ.items()
           if not k.upper().startswith(("WEBVIEW2_", "OPEN_ARCHIVE_", "OA_", "QZ_",
                                        "QING_TEST_", "QING_ZIP_"))}
    env.update(extra_env or {})
    # Keep USERPROFILE consistent with the Windows logon for WebView2.
    # The app uses LOCALAPPDATA for vault/recovery/cache and WebView2 has
    # its own explicit data directory. No existing application profile is used.
    for var, leaf in [("LOCALAPPDATA", "local"), ("APPDATA", "roaming"),
                      ("TEMP", "temp"), ("WEBVIEW2_USER_DATA_FOLDER", "webview")]:
        folder = profile / leaf
        folder.mkdir(exist_ok=True)
        require(folder.resolve().parent == profile, "Profile directory left test root")
        env[var] = str(folder)
    env["TMP"] = env["TMPDIR"] = env["TEMP"]
    env["QING_ZIP_ISOLATED"] = "1"
    if webview:
        for stale in (profile / "webview").rglob("DevToolsActivePort"):
            require(stale.resolve().is_relative_to(profile), "Invalid debugger marker")
            stale.unlink()
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = (
            "--remote-debugging-port=0 --remote-debugging-address=127.0.0.1")
    return env


@dataclass
class OwnedApp:
    exe: Path
    pid: int
    process: object
    desktop: object
    job: object
    profile: Path
    start: float

    def windows(self):
        result = []

        def visit(hwnd, _):
            if (win32process.GetWindowThreadProcessId(hwnd)[1] == self.pid
                    and win32gui.IsWindowVisible(hwnd)):
                x1, y1, x2, y2 = win32gui.GetWindowRect(hwnd)
                if x2 - x1 > 100 and y2 - y1 > 60:
                    result.append(((x2 - x1) * (y2 - y1), hwnd))
            return True

        # An empty, just-created desktop may return FALSE without setting
        # LastError. Avoid attributing a previous API's status to this call.
        win32api.SetLastError(0)
        win32gui.EnumDesktopWindows(self.desktop, visit, None)
        return [h for _, h in sorted(result, reverse=True)]

    def hwnd(self, timeout=15, predicate=None):
        deadline = time.perf_counter() + timeout
        while True:
            require(self.alive(), f"Owned process exited: {self.exit_code()}")
            for window in self.windows():
                if predicate is None or predicate(window):
                    return window
            if time.perf_counter() >= deadline:
                raise TimeoutError("Expected owned window did not appear on the private desktop")
            time.sleep(.002)

    def check(self, hwnd):
        require(self.alive() and hwnd in self.windows(), "Window owner changed")

    def alive(self):
        return win32event.WaitForSingleObject(self.process, 0) == win32event.WAIT_TIMEOUT

    def exit_code(self):
        return win32process.GetExitCodeProcess(self.process)

    def pids(self):
        return sorted(win32job.QueryInformationJobObject(
            self.job, win32job.JobObjectBasicProcessIdList))

    def accounting(self):
        return win32job.QueryInformationJobObject(
            self.job, win32job.JobObjectBasicAccountingInformation)

    def info(self, hwnd):
        self.check(hwnd)
        rect = win32gui.GetWindowRect(hwnd)
        monitor = win32api.GetMonitorInfo(win32api.MonitorFromWindow(hwnd, 2))
        return dict(rect=rect, client=win32gui.GetClientRect(hwnd),
                    title=win32gui.GetWindowText(hwnd), window_class=win32gui.GetClassName(hwnd),
                    dpi=user.GetDpiForWindow(hwnd), monitor=monitor["Device"],
                    hz=win32api.EnumDisplaySettings(monitor["Device"], -1).DisplayFrequency)

    def capture(self, hwnd):
        """Print just our window. No desktop capture, cursor moves or global input."""
        from PIL import Image

        self.check(hwnd)
        x, y, right, bottom = win32gui.GetWindowRect(hwnd)
        width, height = right - x, bottom - y
        # A top-down, uncompressed 32-bit DIB. Never capture the foreground
        # desktop if the compositor doesn't supply an offscreen bitmap.
        header = struct.pack("<IiiHHIIiiII", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
        bits = w.LPVOID()
        dc = win32gui.GetWindowDC(hwnd)
        target = bitmap = old = None
        try:
            target = win32gui.CreateCompatibleDC(dc)
            bitmap = gdi.CreateDIBSection(dc, header, 0, c.byref(bits), None, 0)
            if not bitmap:
                raise c.WinError(c.get_last_error())
            old = win32gui.SelectObject(target, bitmap)
            require(user.PrintWindow(hwnd, target, 2),
                    "PrintWindow did not return rendered content")
            gdi.GdiFlush()
            return Image.frombytes("RGB", (width, height),
                                   c.string_at(bits, width * height * 4), "raw", "BGRX")
        finally:
            if old:
                win32gui.SelectObject(target, old)
            if bitmap:
                win32gui.DeleteObject(bitmap)
            if target:
                win32gui.DeleteDC(target)
            win32gui.ReleaseDC(hwnd, dc)

    @contextmanager
    def legacy_page(self):
        from websockets.sync.client import connect

        url = LEGACY["endpoint"](self.profile / "webview", self.process)
        with connect(url, proxy=None, open_timeout=5, close_timeout=2, max_size=2**25) as sock:
            page = LEGACY["Page"](sock, self.desktop, self.pid)
            page.wait("Boolean(window.__TAURI__?.core)")
            identity = page.call("Runtime.evaluate", awaitPromise=True, returnByValue=True,
                                 expression="window.__TAURI__.core.invoke('current_executable')")
            require(Path(identity["result"]["value"]).resolve() == self.exe,
                    "Attached to an unexpected executable")
            yield page


def failed_process(process, record):
    """Keep the primary failure and exit diagnostics when the owned process is exiting."""
    wait = win32event.WaitForSingleObject
    ended = win32event.WAIT_OBJECT_0
    # A GUI can still be unwinding when its UIA endpoint disappears. Never
    # convert that into a normal close, even if the process goes away by itself.
    if wait(process, 500) == ended:
        record["exit_before_cleanup"] = win32process.GetExitCodeProcess(process)
        return
    record["forced_cleanup"] = True
    try:
        win32process.TerminateProcess(process, 1)
    except pywintypes.error as exc:
        if exc.winerror != 5 or wait(process, 5000) != ended:
            raise
        record["exit_during_cleanup"] = win32process.GetExitCodeProcess(process)
        return
    require(wait(process, 5000) == ended, "Failed to stop the disposable process")


@contextmanager
def private_app(exe, arguments, profile, record, *, webview=False, extra_env=None,
                expect_exit=False, accept_exit=False, close_timeout_ms=10000):
    """Launch an isolated process without requesting DESKTOP_SWITCHDESKTOP access.

    WebView instrumentation is opt-in. Paired OS measurements keep it off for
    both builds. An ordinary close must succeed before a trial counts.
    """
    exe = Path(exe).resolve(strict=True)
    profile = Path(profile).resolve()
    env = environment(profile, webview, extra_env)
    name = "QzBench" + uuid.uuid4().hex
    desktop = win32service.CreateDesktop(name, 0, 0x00ff, None)
    process = thread = job = None
    exited = False
    try:
        job = win32job.CreateJobObject(None, name + "Job")
        limits = win32job.QueryInformationJobObject(job, win32job.JobObjectExtendedLimitInformation)
        limits["BasicLimitInformation"]["LimitFlags"] |= win32job.JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        win32job.SetInformationJobObject(job, win32job.JobObjectExtendedLimitInformation, limits)
        startup = win32process.STARTUPINFO()
        startup.lpDesktop = name
        if exe.name.lower() not in ("qing-zip.exe", "obz-gui.exe"):
            require(not any(n == exe.name.lower() for _, n in
                            LEGACY["BROWSE"]["process_entries"]().values()),
                    "A separate instance of this build is already running")
        LEGACY["guard"](["0.18.0"])
        command = subprocess.list2cmdline([str(exe), *map(str, arguments)])
        diagnostic = env.get("QING_ZIP_LAUNCH_TIMES") == "1"
        start = time.perf_counter()
        process, thread, pid, _ = win32process.CreateProcess(
            str(exe), command, None, None, False,
            win32con.CREATE_UNICODE_ENVIRONMENT | win32con.CREATE_SUSPENDED,
            env, str(profile), startup)
        if diagnostic:
            record["create_suspended_ms"] = ms(start)
        record.update(pid=pid, desktop=name, webview_instrumented=webview)
        win32job.AssignProcessToJobObject(job, process)
        if diagnostic:
            record["before_resume_ms"] = ms(start)
            record["resume_unix_us"] = time.time_ns() // 1000
        win32process.ResumeThread(thread)
        app = OwnedApp(exe, pid, process, desktop, job, profile, start)
        with dpi_aware():
            yield app
            if not expect_exit and not (accept_exit and not app.alive()):
                hwnd = app.hwnd(1)
                app.check(hwnd)
                win32gui.PostMessage(hwnd, win32con.WM_CLOSE, 0, 0)
            require(win32event.WaitForSingleObject(process, close_timeout_ms) ==
                    win32event.WAIT_OBJECT_0, "Owned GUI did not close normally")
            exited = True
            record.update(exit=app.exit_code(), lifetime_ms=ms(start),
                          accounting=app.accounting())
            record["peak_job_commit"] = win32job.QueryInformationJobObject(
                job, win32job.JobObjectExtendedLimitInformation)["PeakJobMemoryUsed"]
            require(record["exit"] == 0, f"Owned GUI exited with {record['exit']}")
            # WebView children can remain alive briefly after root exit. Give
            # them time to flush the temporary profile before its warm reuse.
            deadline = time.monotonic() + 5
            while app.pids() and time.monotonic() < deadline:
                time.sleep(.01)
            record.update(children_after_grace=app.pids(), tree_cleanup_ms=ms(start))
            require(not record["children_after_grace"], "Child processes outlived the GUI")
    finally:
        try:
            if process is not None and not exited:
                failed_process(process, record)
        finally:
            for handle in (thread, process, job):
                if handle is not None:
                    handle.Close()
            # Detach before CloseDesktop to avoid a stale PyHDESK finalizer.
            if not user.CloseDesktop(desktop.Detach()):
                raise c.WinError(c.get_last_error())


@contextmanager
def temporary_data():
    """Automatically clean up only the ordinary disposable data we created."""
    area = tempfile.TemporaryDirectory(prefix="qing-native-")
    root = Path(area.name).resolve()
    try:
        yield root
    finally:
        require(root.parent == Path(tempfile.gettempdir()).resolve()
                and root.name.startswith("qing-native-"), "Unexpected temporary path")
        deadline = time.monotonic() + 12
        while True:
            try:
                area.cleanup()
                break
            except OSError as error:
                if getattr(error, "winerror", None) not in (5, 32, 145) or time.monotonic() >= deadline:
                    raise
                time.sleep(.2)
