"""Observe repeated large ZIP64 browsing in an isolated, real WebView2 window.

Uses the same private desktop as check-recovery-desktop.py plus psutil.
Only the two synthetic paths are seeded in the temporary recent-files list.
The application handles all listing, search, navigation and preview actions.
"""
import argparse
import gc
import json
from pathlib import Path
import runpy
import struct
import tempfile
import time
import zipfile
import zlib

import psutil
from playwright.sync_api import Error, expect
import win32event
import win32process

desktop = runpy.run_path(str(Path(__file__).with_name("check-nested-multi-layer.py")))
Window = runpy.run_path(str(Path(__file__).with_name("check-recovery-desktop.py")))["Window"]
DEPTH = 6


def make_archives(folder, count):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    header = struct.pack(">IIBBBBB", 128, 128, 8, 2, 0, 0, 0)
    pixels = (b"\0" + bytes((64, 110, 190)) * 128) * 128
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
    png += chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b"")
    big, deep = folder / "many-zip64.zip", folder / "deep-preview.zip"
    with zipfile.ZipFile(big, "w", allowZip64=True) as archive:
        for i in range(count):
            archive.writestr(f"pic-{i:06d}.txt", b"abc")
    with zipfile.ZipFile(deep, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("/".join([f"目录{i}" for i in range(DEPTH)] + ["blue.png"]), png)
    return big, deep


def sample(session, host, phase, cycle, since):
    by_role = {}
    webview_roles = {}
    for task in [host, *host.children(recursive=True)]:
        try:
            role = "host" if task.pid == host.pid else (
                "webview" if task.name().lower() == "msedgewebview2.exe" else "other"
            )
            memory = task.memory_info()
            if role == "webview":
                kind = next((arg.split("=", 1)[1] for arg in task.cmdline()
                             if arg.startswith("--type=")), "browser")
                part = webview_roles.setdefault(kind, {"private": 0, "working_set": 0})
                part["private"] += memory.private
                part["working_set"] += memory.rss
            entry = by_role.setdefault(role, {"processes": 0, "private": 0, "working_set": 0})
            entry["processes"] += 1
            entry["private"] += memory.private
            entry["working_set"] += memory.rss
        except psutil.NoSuchProcess:
            continue
    heap = session.send("Runtime.getHeapUsage")
    dom = session.send("Memory.getDOMCounters")
    return dict(phase=phase, cycle=cycle, elapsed=round(time.monotonic() - since, 3),
                processes=by_role, webview_roles=webview_roles,
                total_private=sum(t["private"] for t in by_role.values()),
                total_working_set=sum(t["working_set"] for t in by_role.values()),
                heap=heap, dom=dom)


def observe(args, folder, big, deep):
    profile = folder / "profile"
    profile.mkdir()
    result = dict(version=args.exe.name, rows=args.rows, cycles=args.cycles, depth=DEPTH,
                  units="bytes and seconds", observations=[], timings=[])
    with desktop["private_process"](args.exe, profile, None) as (page, process, pid):
        page.locator('[data-action="app-menu"]').wait_for()
        page.evaluate("paths => localStorage.setItem('qing-recent', JSON.stringify(paths))",
                      [str(big), str(deep)])
        page.reload()
        ui = Window(page, args.receipt.parent)
        page.set_default_timeout(18000)
        small = ui.loc("[data-recent]").filter(has_text=deep.name)
        large = ui.loc("[data-recent]").filter(has_text=big.name)
        expect(large).to_be_visible()
        host = psutil.Process(pid)
        start = time.monotonic()

        def record(phase):
            row = sample(ui.session, host, phase, cycle, start)
            result["observations"].append(row)
            if phase != "both":
                print(phase, cycle, "private MiB", round(row["total_private"] / 2**20, 1),
                      "heap MiB", round(row["heap"]["usedSize"] / 2**20, 1), flush=True)
                args.receipt.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")

        cycle = 0
        record("home")
        for cycle in range(1, args.cycles + 1):
            then = time.monotonic()
            large.click()
            first = ui.loc('[data-select="pic-000000.txt"]')
            expect(first).to_be_visible(timeout=30000)
            timing = {"cycle": cycle, "open": round(time.monotonic() - then, 4)}
            timing["rendered"] = ui.loc("#qa-rows [data-select]").count()
            assert timing["rendered"] < 100
            ui.loc('button[data-entry="pic-000000.txt"]').click()
            page.keyboard.press("Control+a")
            expect(ui.loc("#qa-rows [data-select]").last).to_be_checked()
            last = f"pic-{args.rows - 1:06d}.txt"
            ui.loc("#qa-search").fill(last)
            expect(ui.loc("#qa-rows [data-select]")).to_have_count(1)
            expect(ui.loc(f'[data-select="{last}"]')).to_be_checked()
            ui.click("app-menu")
            ui.loc('#oa-menu [data-action="recent-menu"]').click()
            small.click()
            expect(ui.loc("[data-archive-tab]")).to_have_count(2)
            for i in range(DEPTH):
                ui.loc("button[data-entry]").filter(has_text=f"目录{i}").first.dblclick()
            ui.loc("button[data-entry]").filter(has_text="blue.png").first.click(button="right")
            ui.click("preview-selected")
            expect(ui.loc("#qa-file-preview img")).to_have_js_property("naturalWidth", 128)
            ui.close_dialog()
            record("both")
            ui.loc("[data-tab-close]").last.click()
            expect(ui.loc(f'[data-select="{last}"]')).to_be_checked()
            ui.loc("[data-tab-close]").click()
            expect(large).to_be_visible()
            timing["cycle_time"] = round(time.monotonic() - then, 4)
            result["timings"].append(timing)
            page.wait_for_timeout(1000)
            record("closed+1")
            assert not ui.errors, ui.errors
        for delay, phase in ((9000, "idle+10"), (20000, "idle+30")):
            page.wait_for_timeout(delay)
            record(phase)
        # Diagnostic only. All preceding measurements reflect normal garbage collection.
        ui.session.send("HeapProfiler.collectGarbage")
        page.wait_for_timeout(750)
        record("forced-js-gc")
        try:
            ui.loc('[data-window="close"]').click()
        except Error:
            pass
        assert win32event.WaitForSingleObject(process, 10000) == win32event.WAIT_OBJECT_0
        assert win32process.GetExitCodeProcess(process) == 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--receipt", type=Path, required=True)
    parser.add_argument("--cycles", type=int, default=30)
    parser.add_argument("--rows", type=int, default=100000)
    args = parser.parse_args()
    args.exe = args.exe.resolve(strict=True)
    args.receipt.parent.mkdir(parents=True, exist_ok=True)
    if args.cycles < 1 or not 65536 <= args.rows <= 999999:
        parser.error("use at least one cycle and 65536 to 999999 rows for ZIP64")
    with tempfile.TemporaryDirectory(prefix="qz-memory-") as name:
        path = Path(name)
        files = make_archives(path, args.rows)
        gc.collect()
        try:
            observe(args, path, *files)
        finally:
            # Handle late WebView2 profile flushes even on a failed assertion.
            time.sleep(.75)


if __name__ == "__main__":
    main()
