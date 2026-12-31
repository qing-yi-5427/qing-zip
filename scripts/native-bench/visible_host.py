"""Opt-in, bounded native-only host. No desktop switch, input hook, activation or images."""
from __future__ import annotations

from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as w
import os
import subprocess
import threading
import time
import uuid

import win32api
import win32con
import win32event
import win32gui
import win32job
import win32process
import winerror

from host import LEGACY, OwnedApp, dpi_aware, environment, require, user
from passive import PASSIVE_ENV, check_window


MIN_IDLE_MS = 15 * 60 * 1000
MAX_LIFETIME = 10.0
kernel = c.WinDLL("kernel32", use_last_error=True)
shell = c.WinDLL("shell32", use_last_error=True)
dwm = c.WinDLL("dwmapi", use_last_error=True)
dwm.DwmGetWindowAttribute.argtypes = [w.HWND, w.DWORD, w.LPVOID, w.DWORD]
dwm.DwmGetWindowAttribute.restype = w.LONG
kernel.GetTickCount64.restype = c.c_ulonglong
kernel.ResumeThread.argtypes = [w.HANDLE]
kernel.ResumeThread.restype = w.DWORD
kernel.WTSGetActiveConsoleSessionId.restype = w.DWORD
kernel.ProcessIdToSessionId.argtypes = [w.DWORD, c.POINTER(w.DWORD)]
kernel.ProcessIdToSessionId.restype = w.BOOL
user.OpenInputDesktop.argtypes = [w.DWORD, w.BOOL, w.DWORD]
user.OpenInputDesktop.restype = w.HANDLE
user.GetUserObjectInformationW.argtypes = [w.HANDLE, w.INT, w.LPVOID, w.DWORD, c.POINTER(w.DWORD)]
user.GetUserObjectInformationW.restype = w.BOOL
shell.SHQueryUserNotificationState.argtypes = [c.POINTER(w.DWORD)]
shell.SHQueryUserNotificationState.restype = w.LONG


def idle_enough(now, last_input):
    # The only input observable is a session-wide tick. Reject ambiguous
    # wraparound, future values and every change, including a backward jump.
    return 0 < last_input <= 0xffffffff and MIN_IDLE_MS <= ((now - last_input) & 0xffffffff) < 2**31


def local_session():
    require(not win32api.GetSystemMetrics(0x1000), "Remote session")
    sid = w.DWORD()
    require(kernel.ProcessIdToSessionId(os.getpid(), c.byref(sid)) and
            sid.value == kernel.WTSGetActiveConsoleSessionId() != 0xffffffff,
            "Not the local console session")
    desktop = user.OpenInputDesktop(0, False, 1)  # DESKTOP_READOBJECTS only
    require(desktop, "No readable input desktop")
    try:
        name, size = c.create_unicode_buffer(96), w.DWORD()
        require(user.GetUserObjectInformationW(desktop, 2, name, c.sizeof(name), c.byref(size))
                and name.value.casefold() == "default", "Not the local default desktop")
    finally:
        require(user.CloseDesktop(desktop), "Could not release desktop reference")
    state = w.DWORD()
    require(shell.SHQueryUserNotificationState(c.byref(state)) == 0 and state.value == 5,
            "Session busy, locked, full-screen or in presentation mode")


class QuietSession:
    """Never retain foreground identity or input timestamps in output."""
    def __init__(self):
        self.last = win32api.GetLastInputInfo() & 0xffffffff
        require(idle_enough(kernel.GetTickCount64(), self.last), "Insufficient idle time")
        local_session()
        self.anchor = win32gui.GetForegroundWindow()
        require(self.anchor, "No stable foreground window")
        self.check()

    def check(self):
        require((win32api.GetLastInputInfo() & 0xffffffff) == self.last, "Input activity")
        require(win32gui.GetForegroundWindow() == self.anchor, "Foreground changed")


class VisibleApp(OwnedApp):
    """Enumerate only this process's known GUI thread, never desktop windows."""
    def windows(self):
        self.quiet.check()
        result, own = [], []

        def visit(hwnd, _):
            own.append(hwnd)
            return True

        win32api.SetLastError(0)
        try:
            win32gui.EnumThreadWindows(self.tid, visit, None)
        except win32gui.error as e:
            if e.winerror or own:
                raise
        for hwnd in own:
            tid, pid = win32process.GetWindowThreadProcessId(hwnd)
            require(pid == self.pid and tid == self.tid, "Unexpected window owner")
            if win32gui.IsWindowVisible(hwnd):
                self.check(hwnd)
                result.append(hwnd)
        require(len(result) <= 1, "Unexpected auxiliary window")
        return result

    def capture(self, hwnd):
        raise RuntimeError("Capture is disabled on the visible desktop")

    def check(self, hwnd):
        self.quiet.check()
        # pywin32 versions can return a list or tuple. Check each identifier.
        require(self.alive(), "GUI process exited")
        tid, pid = win32process.GetWindowThreadProcessId(hwnd)
        require(tid == self.tid and pid == self.pid, "Unexpected GUI target")
        state = check_window(self, hwnd)
        require(not (int(state["extended_style"], 16) & 0x40000), "Taskbar forcing is enabled")
        cloaked = w.DWORD()
        require(dwm.DwmGetWindowAttribute(hwnd, 14, c.byref(cloaked), c.sizeof(cloaked)) == 0
                and not cloaked.value, "Cloaked or unmeasurable window")


@contextmanager
def monitor(app, record):
    stop = threading.Event()
    ended = []
    started = time.monotonic()

    def observe():
        last = checked = started
        gap = 0.
        trips = 0
        try:
            while not stop.wait(.003):
                now = time.monotonic()
                app.quiet.check()
                require(now-started < MAX_LIFETIME, "Time limit")
                gap = max(gap, now-last)
                require(gap < .08, "Supervisor delay")
                if now-checked > .2:
                    local_session()
                    checked = now
                last = now
                trips += 1
        except BaseException as error:
            ended.append(error)
            # Only this run's newly created Job can reach the supervisor.
            # Stop its processes regardless of the GUI's health.
            win32job.TerminateJobObject(app.job, 1)
        finally:
            record.update(checks=trips, max_poll_ms=round(gap*1000, 3), guard_tripped=bool(ended))

    watcher = threading.Thread(target=observe, name="qing-visible-guard")
    watcher.start()
    try:
        yield
    finally:
        stop.set()
        watcher.join()
        if ended:
            raise ended[0]
        app.quiet.check()


def new_empty_job():
    """The local pywin32 requires a string. Never configure an existing Job."""
    name = "QzBench" + uuid.uuid4().hex + "Job"
    win32api.SetLastError(0)
    job = win32job.CreateJobObject(None, name)
    try:
        status = win32api.GetLastError()
        require(status != winerror.ERROR_ALREADY_EXISTS, "Job name collision")
        require(status == winerror.ERROR_SUCCESS, f"Unexpected Job status {status}")
        info = win32job.QueryInformationJobObject(job, win32job.JobObjectBasicAccountingInformation)
        require(info["TotalProcesses"] == 0, "Expected a new, empty Job")
        limits = win32job.QueryInformationJobObject(job, win32job.JobObjectExtendedLimitInformation)
        limits["BasicLimitInformation"]["LimitFlags"] |= win32job.JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        win32job.SetInformationJobObject(job, win32job.JobObjectExtendedLimitInformation, limits)
        return job
    except BaseException:
        job.Close()
        raise


@contextmanager
def bounded_window(exe, archive, profile, row, quiet):
    """Only for a validated native Release already preflighted on a private desktop."""
    env = environment(profile, False, PASSIVE_ENV)
    startup = win32process.STARTUPINFO()
    startup.lpDesktop = r"WinSta0\Default"
    startup.dwFlags |= win32con.STARTF_USESHOWWINDOW
    startup.wShowWindow = win32con.SW_SHOWNOACTIVATE
    job = new_empty_job()
    process = thread = None
    assigned = False
    try:
        # Match the private desktop guard even if the preflight was hours ago.
        LEGACY["guard"](["0.18.0"])
        local_session()
        quiet.check()
        start = time.perf_counter()
        process, thread, pid, tid = win32process.CreateProcess(
            str(exe), subprocess.list2cmdline([str(exe), str(archive)]), None, None, False,
            win32con.CREATE_UNICODE_ENVIRONMENT | win32con.CREATE_SUSPENDED,
            env, str(profile), startup)
        win32job.AssignProcessToJobObject(job, process)
        assigned = True
        app = VisibleApp(exe, pid, process, None, job, profile, start)
        app.tid, app.quiet = tid, quiet
        row["pid"] = pid
        with dpi_aware(), monitor(app, row["supervisor"]):
            quiet.check()
            require(app.pids() == [pid], "Unexpected initial Job membership")
            local_session()
            quiet.check()
            require(kernel.ResumeThread(int(thread)) == 1, "Unexpected suspension count")
            yield app
            hwnd = app.hwnd(.5)
            app.check(hwnd)
            win32gui.PostMessage(hwnd, win32con.WM_CLOSE, 0, 0)
            require(win32event.WaitForSingleObject(process, 1000) == win32event.WAIT_OBJECT_0,
                    "Native window did not close")
            row.update(exit=app.exit_code(), children_after_grace=app.pids(),
                       lifetime_ms=(time.perf_counter()-start)*1000)
            require(row["exit"] == 0 and not row["children_after_grace"], "Unexpected Job exit")
    finally:
        try:
            if (process is not None and
                    win32event.WaitForSingleObject(process, 0) == win32event.WAIT_TIMEOUT):
                if assigned:
                    win32job.TerminateJobObject(job, 1)
                else:
                    win32process.TerminateProcess(process, 1)
                win32event.WaitForSingleObject(process, 1000)
        finally:
            job.Close()
            for handle in (thread, process):
                if handle is not None:
                    handle.Close()
