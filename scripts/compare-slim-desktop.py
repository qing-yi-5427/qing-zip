"""Exercise two portable x64 GUIs on new, never activated Windows desktops.

Requires Python 3.11+, pywin32 and websockets 16. CDP input drives the real UI.
Each launch uses a fresh profile. Results describe an offscreen desktop, including
process startup and CDP discovery, with no system cache flush or foreground test.
"""

import argparse
import base64
from contextlib import closing, contextmanager
import ctypes
from ctypes import wintypes as wt
import hashlib
from http.client import HTTPConnection, HTTPException
import json
import os
from pathlib import Path
import platform
import runpy
import statistics
import struct
import subprocess
import time
from urllib.parse import urlsplit
import uuid
import zipfile

import win32api
import win32con
import win32event
import win32gui
import win32job
import win32process
import win32service
from websockets.sync.client import connect


HERE = Path(__file__).resolve().parent
BROWSE = runpy.run_path(str(HERE / "measure-webview-archive.py"))
MEMORY = BROWSE["ProcessMemoryCounters"]
IMAGE = "gallery/qz-needle.png"
COUNT = 2048


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def ms(start):
    return round((time.perf_counter() - start) * 1000, 3)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def identify(exe):
    require(exe.name.lower() in ("qing-zip.exe", "obz-gui.exe"), "Expected a packaged GUI")
    with exe.open("rb") as stream:
        stream.seek(60)
        stream.seek(struct.unpack("<I", stream.read(4))[0])
        require(stream.read(6) == b"PE\0\0\x64\x86", f"Expected x64 image: {exe}")
        stream.seek(24 + 68 - 6, 1)
        require(stream.read(2) == b"\x02\0", f"Expected GUI subsystem: {exe}")
    info = win32api.GetFileVersionInfo(str(exe), "\\")
    a, b = info["ProductVersionMS"], info["ProductVersionLS"]
    return {"exe": str(exe), "version": f"{a >> 16}.{a & 65535}.{b >> 16}",
            "images": {p.name: {"bytes": p.stat().st_size, "sha256": digest(p)}
                       for p in sorted(exe.parent.iterdir()) if p.suffix.lower() in (".exe", ".dll")}}


def guard(versions):
    if any(name in ("qing-zip.exe", "obz-gui.exe")
           for _, name in BROWSE["process_entries"]().values()):
        raise RuntimeError("An existing qing-zip process is active, refusing to launch")
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenMutexW.argtypes = (wt.DWORD, wt.BOOL, wt.LPCWSTR)
    kernel.OpenMutexW.restype = wt.HANDLE
    suffixes = {""}
    for version in versions:
        suffixes.update(("_" + version, "_" + version.rsplit(".", 1)[0]))
    for suffix in suffixes:
        mutex = kernel.OpenMutexW(win32con.SYNCHRONIZE, False, f"dev.openarchive.app{suffix}-sim")
        if mutex:
            win32api.CloseHandle(mutex)
            raise RuntimeError("The qing-zip instance mutex is already in use")
        if ctypes.get_last_error() != 2:
            raise ctypes.WinError(ctypes.get_last_error())


def environment(work, *, reuse=False):
    env = {k: v for k, v in os.environ.items()
           if not k.upper().startswith(("WEBVIEW2_", "OPEN_ARCHIVE_", "OA_", "QING_TEST_", "QING_ZIP_"))}
    # WebView2 suppresses the debug endpoint if USERPROFILE disagrees with the logon.
    # Isolate the browser data and app-specific storage directly.
    for key, leaf in (("APPDATA", "roaming"), ("LOCALAPPDATA", "local"),
                      ("WEBVIEW2_USER_DATA_FOLDER", "webview"), ("TEMP", "temp")):
        path = work / leaf
        path.mkdir(parents=True, exist_ok=reuse)
        env[key] = str(path)
    env["TMP"] = env["TEMP"]
    env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = (
        "--remote-debugging-port=0 --remote-debugging-address=127.0.0.1")
    return env


def owned_window(desktop, pid):
    windows = []

    def visit(hwnd, _):
        if (win32process.GetWindowThreadProcessId(hwnd)[1] == pid and win32gui.IsWindowVisible(hwnd)
                and win32gui.GetClassName(hwnd) == "Tauri Window"):
            left, top, right, bottom = win32gui.GetWindowRect(hwnd)
            if right - left > 200 and bottom - top > 200:
                windows.append(hwnd)
        return True

    win32gui.EnumDesktopWindows(desktop, visit, None)
    return next(iter(windows), None)


@contextmanager
def private_process(exe, archive, work, versions, row, *, reuse=False):
    env = environment(work, reuse=reuse)
    name = "QzSlim" + uuid.uuid4().hex
    # No DESKTOP_SWITCHDESKTOP access. Never move the driver's input thread.
    desktop = win32service.CreateDesktop(name, 0, 0x00ff, None)
    process = thread = job = None
    try:
        job = win32job.CreateJobObject(None, name + "Job")
        limits = win32job.QueryInformationJobObject(job, win32job.JobObjectExtendedLimitInformation)
        limits["BasicLimitInformation"]["LimitFlags"] |= win32job.JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        win32job.SetInformationJobObject(job, win32job.JobObjectExtendedLimitInformation, limits)
        startup = win32process.STARTUPINFO()
        startup.lpDesktop = name
        guard(versions)
        start = time.perf_counter()
        process, thread, pid, _ = win32process.CreateProcess(
            str(exe), subprocess.list2cmdline([str(exe), str(archive)]), None, None, False,
            win32con.CREATE_UNICODE_ENVIRONMENT | win32con.CREATE_SUSPENDED, env, str(work), startup)
        row.update(pid=pid, private_desktop=name)
        win32job.AssignProcessToJobObject(job, process)
        win32process.ResumeThread(thread)
        yield process, desktop, pid, start
        hwnd = owned_window(desktop, pid)
        require(hwnd and win32process.GetWindowThreadProcessId(hwnd)[1] == pid,
                "Lost the owned window before close")
        win32gui.PostMessage(hwnd, win32con.WM_CLOSE, 0, 0)
        require(win32event.WaitForSingleObject(process, 10000) == win32event.WAIT_OBJECT_0,
                "GUI did not close normally")
        row["exit"] = win32process.GetExitCodeProcess(process)
        require(row["exit"] == 0, f"GUI exited with {row['exit']}")
    finally:
        if process is not None and win32event.WaitForSingleObject(process, 0) == win32event.WAIT_TIMEOUT:
            # This handle belongs to our suspended/started child, never an existing instance.
            win32process.TerminateProcess(process, 1)
            win32event.WaitForSingleObject(process, 5000)
        for handle in (thread, process, job):
            if handle is not None:
                handle.Close()
        # PyHDESK.CloseDesktop leaves the native handle in the wrapper on
        # some pywin32 versions. A later finalizer could close a reused handle.
        closer = ctypes.WinDLL("user32", use_last_error=True).CloseDesktop
        closer.argtypes, closer.restype = (wt.HANDLE,), wt.BOOL
        if not closer(desktop.Detach()):
            raise ctypes.WinError(ctypes.get_last_error())


def endpoint(profile, process):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        require(win32event.WaitForSingleObject(process, 0) == win32event.WAIT_TIMEOUT,
                "Owned GUI exited before WebView2 was ready")
        try:
            marker = next(profile.rglob("DevToolsActivePort"))
            port = int(marker.read_text().splitlines()[0])
            with closing(HTTPConnection("127.0.0.1", port, timeout=1)) as http:
                http.request("GET", "/json/list")
                pages = json.load(http.getresponse())
            page = next(p for p in pages if p.get("type") == "page"
                        and urlsplit(p["url"]).hostname == "tauri.localhost")
            ws = urlsplit(page["webSocketDebuggerUrl"])
            require(ws.scheme == "ws" and ws.hostname in ("127.0.0.1", "localhost")
                    and ws.port == port and ws.path.startswith("/devtools/page/"),
                    "Unexpected private WebView2 debugger address")
            return f"ws://127.0.0.1:{port}{ws.path}"
        except (OSError, HTTPException, ValueError, StopIteration, IndexError):
            time.sleep(.015)
    raise TimeoutError("Private WebView2 did not report its Tauri page on loopback")


class Page:
    # Reuse only the CDP methods. The foreground-window helpers are deliberately absent.
    call = BROWSE["Window"].call
    js = BROWSE["Window"].js
    position = BROWSE["Window"].position
    click = BROWSE["Window"].click
    search = BROWSE["Window"].search

    def __init__(self, socket, desktop, pid):
        self.socket, self.desktop, self.pid = socket, desktop, pid
        self.cdp, self.sequence = None, 0

    def active_view(self):
        return bool(owned_window(self.desktop, self.pid))

    def wait(self, expression, predicate=bool):
        end = time.monotonic() + 15
        while time.monotonic() < end:
            value = self.js(expression)
            if predicate(value):
                return value
            time.sleep(.012)
        raise TimeoutError(f"UI did not reach expected state: {expression[:110]} last={str(value)[:300]}")

    def listing(self, first, count):
        return self.wait(BROWSE["STATE"], lambda s: s and s["logical"] == count and
                         s["visible"] > 0 and s["first"] == first)

    def settle(self):
        # Do not dispatch a second action to a control moving during a transition.
        self.wait("""document.getAnimations().every(a => a.playState !== 'running' ||
                  !Number.isFinite(a.effect?.getComputedTiming().endTime))""")

    def time_image(self, action, selector):
        # Measure the actual input-to-image event in the document. The outer
        # observer polls every 12 ms and can quantize a tiny change to a full tick.
        self.js(f"""(() => {{
            const clock = window.__qingImageClock = {{}};
            const start = e => {{
                if (!e.target.closest({json.dumps(action)})) return;
                clock.start = performance.now();
                document.removeEventListener('click', start, true);
            }};
            const loaded = e => {{
                if (clock.start == null || !e.target.matches?.({json.dumps(selector)})) return;
                clock.end = performance.now();
                document.removeEventListener('load', loaded, true);
            }};
            document.addEventListener('click', start, true);
            document.addEventListener('load', loaded, true);
        }})()""")
        started = time.perf_counter()
        self.click(action)
        image = self.image(selector)
        observed_ms = ms(started)
        elapsed = self.js("window.__qingImageClock.end - window.__qingImageClock.start")
        require(isinstance(elapsed, (int, float)) and 0 <= elapsed <= observed_ms + 1, "Missing click or image load")
        return image, round(elapsed, 3), observed_ms

    def image(self, selector):
        return self.wait(f"""(() => {{
            const i = document.querySelector({json.dumps(selector)});
            if (!i?.complete || !i.naturalWidth || !i.getClientRects().length) return null;
            return {{width:i.naturalWidth, height:i.naturalHeight, src:i.src}};
        }})()""")


def memory(pid, process):
    counters = MEMORY()
    counters.size = ctypes.sizeof(counters)
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.K32GetProcessMemoryInfo.argtypes = [wt.HANDLE, ctypes.POINTER(MEMORY), wt.DWORD]
    if not kernel.K32GetProcessMemoryInfo(int(process), ctypes.byref(counters), counters.size):
        raise ctypes.WinError(ctypes.get_last_error())
    return {**BROWSE["process_memory"](pid), "native_private_commit_bytes": counters.private_commit,
            "native_working_set_bytes": counters.working_set}


def image_info(image):
    prefix, data = image["src"].split(",", 1)
    require(prefix == "data:image/png;base64", "Expected an embedded PNG")
    return {"width": image["width"], "height": image["height"],
            "sha256": hashlib.sha256(base64.b64decode(data, validate=True)).hexdigest()}


def trial(exe, archive, work, versions, fixture, row):
    with private_process(exe, archive, work, versions, row) as (process, desktop, pid, start):
        url = endpoint(work / "webview", process)
        with connect(url, proxy=None, open_timeout=3, close_timeout=1, max_size=2**21) as socket:
            page = Page(socket, desktop, pid)
            page.wait("Boolean(window.__TAURI__?.core)")
            row["webview_ms"] = ms(start)
            row["root"] = page.listing("gallery/", 2)
            row["open_ms"] = ms(start)
            require(page.active_view(), "GUI window not found on its private desktop")
            identity = page.call("Runtime.evaluate", awaitPromise=True, returnByValue=True,
                                 expression="window.__TAURI__.core.invoke('current_executable')")
            require(Path(identity["result"]["value"]).resolve() == exe, "Wrong GUI attached")
            row["webview"] = page.call("Browser.getVersion")["product"]
            page.settle()
            row["open_memory"] = memory(pid, process)

            started = time.perf_counter()
            page.click('button[data-entry="gallery/"]', count=2)
            row["folder"] = page.listing("gallery/file-0000.txt", COUNT + 1)
            row["navigate_ms"] = ms(started)
            page.settle()
            started = time.perf_counter()
            page.search("qz-needle")
            row["filtered"] = page.listing(IMAGE, 1)
            row["search_ms"] = ms(started)
            page.settle()
            page.click(f'input[data-select="{IMAGE}"]')
            page.wait(BROWSE["STATE"], lambda s: s and s["first_selected"])
            page.click("#oa-archive-maintenance")
            page.settle()
            image, row["preview_ms"], row["preview_observed_ms"] = page.time_image(
                '#oa-menu [data-action="archive-preview"]', "#qa-file-preview img.qa-preview")
            row["preview"] = image_info(image)
            require(row["preview"] == fixture, "Displayed preview differs from the input PNG")
            page.settle()
            page.click('#qa-overlay .qa-dialog-footer [data-action="close"]')
            page.wait("document.querySelector('#qa-overlay').hidden")
            page.settle()
            thumb, row["thumbnail_ms"], row["thumbnail_observed_ms"] = page.time_image(
                '.oa-view-switch [data-action="icons"]', f'[data-thumbnail="{IMAGE}"].oa-thumbnail-ready img')
            row["thumbnail"] = image_info(thumb)
            require(0 < thumb["width"] <= 320 and 0 < thumb["height"] <= 320,
                    "Unexpected thumbnail size")
            row["thumbnail_memory"] = memory(pid, process)


def measure(args, report):
    exes = {role: getattr(args, role).resolve(strict=True) for role in ("base", "candidate")}
    builds = report["builds"] = {role: identify(exe) for role, exe in exes.items()}
    versions = {item["version"] for item in builds.values()}
    guard(versions)
    png = (HERE.parent / "qzip-gui/frontend/app-icon.png").read_bytes()
    width, height = struct.unpack(">II", png[16:24])
    fixture = report["png"] = {"width": width, "height": height, "sha256": hashlib.sha256(png).hexdigest()}
    with BROWSE["temporary_profiles"]() as root:
        archive = root / "浏览 样本.zip"
        with zipfile.ZipFile(archive, "x") as z:
            z.writestr(zipfile.ZipInfo("root.txt"), b"archive root")
            for n in range(COUNT):
                z.writestr(zipfile.ZipInfo(f"gallery/file-{n:04}.txt"), b"ordinary test member")
            z.writestr(zipfile.ZipInfo(IMAGE), png, compress_type=zipfile.ZIP_DEFLATED)
        report.update(archive_sha256=digest(archive), archive_entries=COUNT + 2)
        for index in range(args.rounds + 1):
            order = ["base", "candidate"] if index % 2 == 0 else ["candidate", "base"]
            pair = {"order": order}
            if index == 0:
                report["warmup"] = pair
            else:
                report["samples"].append(pair)
            for role in order:
                pair[role] = {}
                trial(exes[role], archive, root / f"{index}-{role}", versions, fixture, pair[role])
                require(digest(archive) == report["archive_sha256"], "Archive was modified")
            require(pair["base"]["thumbnail"] == pair["candidate"]["thumbnail"],
                    "Thumbnail bytes differ between the two builds")
            print(f"Pair {index} complete, open ms  {pair['base']['open_ms']} / "
                  f"{pair['candidate']['open_ms']}", flush=True)
    for key in ("webview_ms", "open_ms", "navigate_ms", "search_ms", "preview_ms", "thumbnail_ms",
                "preview_observed_ms", "thumbnail_observed_ms"):
        report["medians"][key] = {role: statistics.median(s[role][key] for s in report["samples"])
                                  for role in exes}
    for key in ("open_memory", "thumbnail_memory"):
        report["medians"][key] = {
            role: {field: statistics.median(s[role][key][field] for s in report["samples"])
                   for field in report["samples"][0][role][key]} for role in exes}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("base", "candidate", "receipt"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=3)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    report = {"passed": False, "platform": platform.platform(), "script_sha256": digest(Path(__file__)),
              "rounds": args.rounds, "samples": [], "medians": {},
              "measurement": "Private inactive desktops, fresh profiles, warm-up excluded. Startup "
                             "includes CDP discovery. Input to observed DOM. Images use capture-phase click to load events and a separate polling observation. "
                             "Memory snapshots sum native and descendants; working sets can overlap. "
                             "Native counters are also reported separately. No cache flush."}
    args.receipt.parent.mkdir(parents=True, exist_ok=True)
    with args.receipt.open("x", encoding="utf-8") as output:
        try:
            measure(args, report)
            report["passed"] = True
        except Exception as error:
            report["error"] = str(error)
            raise
        finally:
            json.dump(report, output, indent=2, ensure_ascii=False)
            output.write("\n")


if __name__ == "__main__":
    main()
