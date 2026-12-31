"""Read only the child process, its HWND thread and an isolated DWM clock.

No desktop capture or activation. The DwmFlush proxy runs only before and
after the CPU interval on a new, windowless thread on the private desktop.
"""
from __future__ import annotations

from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as w
import re
import threading
import time

import win32process

from host import ms, require
from metrics import process_interval


SECONDS = 30
SETTLE = 10
FLUSH_SAMPLES = 9  # keep the cold call as well as eight subsequent waits
kernel = c.WinDLL("kernel32", use_last_error=True)
user = c.WinDLL("user32", use_last_error=True)


def api(lib, name, restype, *args):
    fn = getattr(lib, name)
    fn.argtypes, fn.restype = args, restype
    return fn


def checked(value):
    if not value:
        raise c.WinError(c.get_last_error())
    return value


def identity(handle, name):
    return checked(api(kernel, name, w.DWORD, w.HANDLE)(handle))


def cpu(handle, kind):
    stamp = c.c_uint64
    created, closed, system, user_time, cycles = (stamp() for _ in range(5))
    times = api(kernel, "Get" + kind + "Times", w.BOOL, w.HANDLE, *([c.POINTER(stamp)] * 4))
    query = api(kernel, "Query" + kind + "CycleTime", w.BOOL, w.HANDLE, c.POINTER(stamp))
    checked(times(handle, c.byref(created), c.byref(closed), c.byref(system), c.byref(user_time)))
    checked(query(handle, c.byref(cycles)))
    # Exit time is undefined for a live handle. The process and thread must
    # still own the same HWND at the end of the interval.
    require(created.value > 0, "Missing counter identity")
    return dict(created=created.value, kernel=system.value, user=user_time.value, cycles=cycles.value)


@contextmanager
def window_thread(app, hwnd):
    app.check(hwnd)
    tid, pid = win32process.GetWindowThreadProcessId(hwnd)
    require(pid == app.pid == identity(int(app.process), "GetProcessId") and pid in app.pids(),
            "Window and Job do not belong to the launched process")
    op = api(kernel, "OpenThread", w.HANDLE, w.DWORD, w.BOOL, w.DWORD)
    thread = checked(op(0x0800, False, tid))  # THREAD_QUERY_LIMITED_INFORMATION
    try:
        require(identity(thread, "GetProcessIdOfThread") == pid
                and identity(thread, "GetThreadId") == tid, "Window thread changed")
        yield tid, thread
        app.check(hwnd)
        require(tuple(win32process.GetWindowThreadProcessId(hwnd)) == (tid, pid)
                and identity(thread, "GetProcessIdOfThread") == pid,
                "Window thread changed during sampling")
    finally:
        checked(api(kernel, "CloseHandle", w.BOOL, w.HANDLE)(thread))


def clock_points(app, hwnd, row):
    """Bracket a sequence of light 1 Hz snapshots with the full Job interval."""
    points = row["points"] = []
    with window_thread(app, hwnd) as (tid, thread):
        row["thread_id"] = tid
        with process_interval(app) as idle:
            first = time.perf_counter()
            for index in range(SECONDS + 1):
                if index:
                    time.sleep(max(0, first + index - time.perf_counter()))
                start = ms(app.start)
                job = app.accounting()
                process = cpu(int(app.process), "Process")
                main = cpu(thread, "Thread")
                points.append(dict(start_ms=start, end_ms=ms(app.start), job=job,
                                   root=process, window_thread=main))
        row["idle"] = idle
        row["end_thread_id"], row["end_owner_pid"] = win32process.GetWindowThreadProcessId(hwnd)


def desktop_name(handle):
    name = c.create_unicode_buffer(256)
    needed = w.DWORD()
    query = api(user, "GetUserObjectInformationW", w.BOOL, w.HANDLE, c.c_int,
                c.c_void_p, w.DWORD, c.POINTER(w.DWORD))
    checked(query(handle, 2, name, c.sizeof(name), c.byref(needed)))  # UOI_NAME
    return name.value


def check_desktop(handle, expected):
    require(re.fullmatch("QzBench[0-9a-f]{32}", expected)
            and desktop_name(handle) == expected, "Not the expected private desktop")


def isolated_flush(handle, expected):
    require(threading.current_thread() is not threading.main_thread(), "Dedicated thread required")
    check_desktop(handle, expected)
    # This association lasts only until the new thread exits. No windows,
    # hooks, default desktop handles or input-desktop operations are used.
    checked(api(user, "SetThreadDesktop", w.BOOL, w.HANDLE)(handle))
    tid = api(kernel, "GetCurrentThreadId", w.DWORD)()
    bound = checked(api(user, "GetThreadDesktop", w.HANDLE, w.DWORD)(tid))
    check_desktop(bound, expected)
    dwm = c.WinDLL("dwmapi", use_last_error=True)
    flush = api(dwm, "DwmFlush", c.c_long)
    values = []
    for _ in range(FLUSH_SAMPLES):
        start = time.perf_counter_ns()
        status = flush()
        # Keep failed HRESULTs. The clock classification will be unavailable,
        # but the isolated Job still provides a useful diagnostic.
        values.append(((time.perf_counter_ns() - start) / 1e6, status))
    return values


def proxy(app, hwnd, row):
    app.check(hwnd)
    handle, expected = int(app.desktop), row["desktop"]
    check_desktop(handle, expected)
    result, errors = [], []

    def work():
        try:
            result.extend(isolated_flush(handle, expected))
        except Exception as exc:
            errors.append(exc)

    start = ms(app.start)
    worker = threading.Thread(target=work, name="qing-private-clock", daemon=True)
    worker.start()
    worker.join(12)
    require(not worker.is_alive(), "DwmFlush probe timeout")
    if errors:
        raise errors[0]
    app.check(hwnd)
    require(len(result) == FLUSH_SAMPLES, "Incomplete compositor probe")
    return dict(start_ms=start, end_ms=ms(app.start), desktop=expected,
                waits_ms=[t for t, _ in result], hresults=[hr for _, hr in result])
