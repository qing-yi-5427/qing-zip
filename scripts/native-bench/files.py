"""Exercise the native dual-pane window through the shipped F6 command.

Use only a trusted local x64 build. Inputs, destinations and preferences are
disposable. The private desktop grants neither permission nor isolation for
stream writes, links, transactional moves, or special filesystem tests.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import time
import zipfile

from PIL import ImageStat
import win32con as wc
import win32gui

from benchmark import MARKER, SIZES, binding, fixture
from host import digest, functional_capture, private_app, require, temporary_data
from inputs import WindowInput
from metrics import job_memory, platform_info
from native_access import Access

TITLE = "文件管理 · qing-zip"
PRESERVE = b"existing file, never replace\n"
TEST_DIR = "ordinary-folder"


def until(app, condition, message, timeout=45):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        require(app.alive(), "Native process exited during " + message)
        if condition():
            return
        time.sleep(.025)
    raise TimeoutError(message)


def capture(app, hwnd, out, name, record):
    """Capture only the verified window, independent of the active desktop."""
    image, rejected = functional_capture(app, hwnd)
    require(max(ImageStat.Stat(image).stddev) > 4, "Blank window at " + name)
    path = out / f"{name}.png"
    image.save(path)
    record["captures"][path.name] = {"sha256": digest(path), "size": image.size}
    if rejected:
        record["captures"][path.name]["black_band_frames"] = rejected


def check_inventory(folder, expected, directories):
    """Verify the exact final inventory including the preserved conflict."""
    entries = list(folder.iterdir())
    require(sorted(p.name for p in entries if p.is_dir()) == sorted(directories),
            "Unexpected directory set")
    require(all(not any((folder / name).iterdir()) for name in directories),
            "Unexpected child of created directory")
    require(sorted(p.name for p in entries if p.is_file()) == sorted(expected),
            "Unexpected final files")
    for name, data in expected.items():
        path = folder / name
        if isinstance(data, bytes):
            require(path.read_bytes() == data, f"Output bytes differ for {name}")
        else:
            require(digest(path) == data, f"Archive changed: {name}")
    return {name: digest(folder / name) for name in sorted(expected)}


def make_case(folder, case):
    folder.mkdir()
    if case == "folders":
        # No explicit directory records. Identical leaf names have distinct
        # meaningful contents, so selecting a wrong parent cannot pass.
        path = folder / "项目资料.zip"
        members = {"A-资料/daily.txt": b"expected first project\n",
                   "B-资料/daily.txt": b"second project\n",
                   "README.txt": b"unrelated root file\n"}
        with zipfile.ZipFile(path, "x") as archive:
            for name, body in members.items():
                info = zipfile.ZipInfo(name, date_time=(2025, 8, 18, 9, 30, 0))
                archive.writestr(info, body, compress_type=zipfile.ZIP_DEFLATED, compresslevel=1)
        return path, {path.name: digest(path)}, members, None, "daily.txt"
    path = fixture(folder, case)
    (folder / MARKER).write_bytes(PRESERVE)
    expected = {path.name: digest(path), MARKER: PRESERVE}
    with zipfile.ZipFile(path) as z:
        names = z.namelist()
        require(len(names) == SIZES[case] and names[0] == MARKER, "Unexpected input fixture")
        last, needle = names[-1], names[len(names) // 2]
        members = {name: z.read(name) for name in (last, needle, MARKER, names[-2], names[-3])}
    return path, expected, members, last, needle


class Driver:
    def __init__(self, app, window, out, info):
        self.app = app
        self.window = window
        self.input = WindowInput(app, window)
        self.out = out
        self.info = info
        self.scale = self.input.scale
        self.access = Access(self.app, self.window)

    def check(self):
        self.app.check(self.window)
        require(win32gui.GetWindowText(self.window) == TITLE, "Unexpected input target")

    def snap(self, label):
        self.check()
        time.sleep(.36)
        capture(self.app, self.window, self.out, label, self.info)

    def key(self, key):
        self.check()
        self.input.key(key)
        time.sleep(.17)

    def click(self, x, y):
        self.check()
        self.input.click(x, y)
        time.sleep(.2)

    def size(self):
        self.check()
        _, _, w, h = win32gui.GetClientRect(self.window)
        require(w >= self.scale * 815 and h >= self.scale * 485,
                "Unexpected window geometry")
        return w / self.scale, h / self.scale

    def conflict_visible(self):
        """The notice stripe is absent while a transfer is still running.

        Both palettes use warm warning text. Keep a capture for visual review
        and also require verified files before treating this as a collision.
        This signal only gates the next action.
        """
        self.check()
        image = self.app.capture(self.window)
        left, top, _, _ = win32gui.GetWindowRect(self.window)
        x, y = win32gui.ClientToScreen(self.window, (0, 0))
        bottom = y - top + win32gui.GetClientRect(self.window)[3]
        stripe = image.crop((x - left + round(13 * self.scale), bottom - round(92 * self.scale),
                             x - left + round(390 * self.scale), bottom - round(62 * self.scale)))
        colors = stripe.getcolors(stripe.width * stripe.height)
        return sum(n for n, (r, g, b) in colors if r - g > 22 and g - b > 20) > 40

    def export(self, folder, expected, name, body, label):
        """Wait for final publication. A rendered success message is insufficient."""
        require(not (folder / name).exists(), "Expected an unused name")
        self.key(wc.VK_F5)

        def published():
            if (folder / name).is_file():
                return True
            notices = [i.name for i in self.access.snapshot() if "源压缩包：" in i.name]
            require(not notices, "Export failed: " + " / ".join(notices))
            return False

        until(self.app, published, "Waiting for " + name)
        self.snap(label)
        expected[name] = body
        check_inventory(folder, expected, [])


def exercise(gui, folder, expected, members, last, needle):
    width, height = gui.size()
    gui.snap("01-open")
    # END exercises the last row even when 100k files share one viewport.
    gui.key(wc.VK_END)
    gui.key(wc.VK_PRIOR)
    gui.snap("01-page-up")
    active = [i.name for i in gui.access.snapshot() if i.focus and i.role == Access.ENTRY]
    require(len(active) == 1 and " B" in active[0], f"Missing focused archive entry: {active}")
    focused = int(active[0].split(" B", 1)[1][:6])
    page = int(last[1:7]) - focused
    require(3 <= page <= height // 32, f"Page Up moved by {page} rows")
    gui.info["page_rows"] = page
    gui.key(wc.VK_NEXT)
    gui.export(folder, expected, last, members[last], "02-last")

    # Query the middle member, not the first or last. The following HOME
    # and export cannot accidentally pass by leaving the filter inactive.
    gui.click(width / 2 - 61, 71)
    gui.input.text(needle.split("-", 1)[0])
    gui.snap("03-filter")
    gui.key(wc.VK_RETURN)
    gui.key(wc.VK_HOME)
    gui.export(folder, expected, needle, members[needle], "04-filter-export")
    gui.key(wc.VK_ESCAPE)
    gui.key(wc.VK_HOME)

    # Default conflict handling must stop, leaving earlier outputs and the
    # pre-existing bytes intact. Next, use only the non-replacing rename policy.
    gui.key(wc.VK_F5)
    until(gui.app, gui.conflict_visible, "Waiting for the no-replace warning")
    gui.snap("05-conflict")
    check_inventory(folder, expected, [])
    gui.click(95, height - 29)
    gui.key(wc.VK_DOWN)
    gui.key(wc.VK_DOWN)
    gui.snap("06-rename-choice")
    gui.key(wc.VK_RETURN)
    renamed = f"{Path(MARKER).stem} (1).txt"
    gui.export(folder, expected, renamed, members[MARKER], "07-both-copies")

    # Descending name order, keyboard selection of the second row plus the
    # third row checkbox. Both outputs are distinct from all earlier probes.
    gui.click(84, 155)
    gui.key(wc.VK_HOME)
    gui.key(wc.VK_DOWN)
    gui.click(19, 251)
    gui.snap("08-two-selected")
    pair = {n: b for n, b in members.items() if n not in (last, needle, MARKER)}
    require(len(pair) == 2, "Expected two adjacent fixture members")
    gui.key(wc.VK_F5)
    until(gui.app, lambda: all((folder / n).is_file() for n in pair), "Exporting two selected rows")
    gui.snap("09-two-exported")
    expected.update(pair)
    check_inventory(folder, expected, [])

    gui.key(wc.VK_TAB)
    gui.key(wc.VK_F7)
    gui.input.text(TEST_DIR)
    gui.key(wc.VK_RETURN)
    until(gui.app, lambda: (folder / TEST_DIR).is_dir(), "Waiting for new folder")
    gui.snap("10-created")
    existing = (folder / TEST_DIR).stat()
    gui.key(wc.VK_F7)
    gui.input.text(TEST_DIR)
    gui.key(wc.VK_RETURN)
    gui.snap("11-existing-folder")
    require(existing.st_ino == (folder / TEST_DIR).stat().st_ino,
            "Duplicate creation replaced the existing folder")
    gui.key(wc.VK_ESCAPE)
    gui.click(width / 2 - 6, height - 212)
    gui.snap("12-scroll")
    gui.input.resize(round(gui.scale * 820), round(gui.scale * 490))
    gui.snap("13-compact")
    compact = gui.app.info(gui.window)
    require(abs(compact["client"][2] / gui.scale - 820) < 2 and
            abs(compact["client"][3] / gui.scale - 490) < 2, "Client resize failed")
    gui.info["compact_window"] = compact
    gui.info["outputs"] = check_inventory(folder, expected, [TEST_DIR])


def exercise_folders(gui, folder, expected, members, needle):
    width, _ = gui.size()
    gui.snap("01-implicit")
    gui.click(width / 2 - 61, 71)
    gui.input.text(needle)
    gui.snap("02-two-parents")
    gui.key(wc.VK_RETURN)
    gui.key(wc.VK_HOME)
    gui.key(wc.VK_F5)
    until(gui.app, gui.conflict_visible, "Waiting for indirect member warning")
    gui.snap("03-indirect-rejected")
    check_inventory(folder, expected, [])
    gui.key(wc.VK_RETURN)
    gui.snap("04-located")
    gui.export(folder, expected, needle, members["A-资料/" + needle], "05-direct-export")
    gui.info["outputs"] = check_inventory(folder, expected, [])


def trial(exe, case, out, info, expected_dpi):
    with temporary_data() as root:
        folder = root / "日常资料"
        archive, expected, members, last, needle = make_case(folder, case)
        profile = root / "profile"
        info.update(case=case, count=SIZES.get(case, len(members)), archive_sha256=expected[archive.name],
                    last=last, needle=needle, captures={})
        try:
            with private_app(exe, [archive], profile, info) as app:
                main = app.hwnd(45, lambda h: archive.name in win32gui.GetWindowText(h))
                info["main"] = app.info(main)
                capture(app, main, out, "00-workbench", info)
                WindowInput(app, main).key(wc.VK_F6)
                hwnd = app.hwnd(15, lambda h: h != main and win32gui.GetWindowText(h) == TITLE)
                info["window"] = app.info(hwnd)
                if expected_dpi:
                    require(expected_dpi == info["window"]["dpi"], "Unexpected actual window DPI")
                info["memory_open"] = job_memory(app)
                gui = Driver(app, hwnd, out, info)
                try:
                    if case == "folders":
                        exercise_folders(gui, folder, expected, members, needle)
                    else:
                        exercise(gui, folder, expected, members, last, needle)
                except Exception:
                    if app.alive() and hwnd in app.windows():
                        capture(app, hwnd, out, "failure", info)
                    raise
                info["memory_end"] = job_memory(app)
                gui.check()
                win32gui.PostMessage(hwnd, wc.WM_CLOSE, 0, 0)
                until(app, lambda: hwnd not in app.windows(), "Closing dual-pane window")
                app.check(main)
            directories = [] if case == "folders" else [TEST_DIR]
            require(check_inventory(folder, expected, directories) == info["outputs"],
                    "Inventory changed during clean shutdown")
        finally:
            for name in ("qing-native-panic.txt", "qing-native-error.txt"):
                diagnostic = profile / "temp" / name
                if diagnostic.is_file():
                    (out / name).write_bytes(diagnostic.read_bytes())


def debug_binding(exe):
    workspace = Path(__file__).resolve().parents[2]
    helpers = ("qzip.exe", "qzip-worker.exe")
    runtime = exe.parent / "runtime"
    # The two helpers may be Release builds. Outside Cargo output, they
    # intentionally require their own complete, adjacent runtime.
    if not runtime.exists() and exe.is_relative_to(workspace / "native" / "target"):
        runtime = workspace / "runtime"
    require((runtime / "nanazip" / "NanaZip.Core.dll").is_file(),
            "Stage the matching x64 runtime beside both helper executables")
    return dict(path=str(exe), sha256=digest(exe),
                helpers={n: digest(exe.with_name(n)) for n in helpers},
                runtime={p.relative_to(runtime.parent).as_posix(): digest(p)
                         for p in sorted(runtime.rglob("*")) if p.is_file()})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--case", choices=["archive", "large", "folders", "both", "all"], default="both")
    parser.add_argument("--expect-dpi", type=int)
    parser.add_argument("--debug", action="store_true", help="Allow a diagnostic debug build")
    args = parser.parse_args()
    exe = args.candidate.resolve(strict=True)
    require(exe.name.lower() == "qing-zip.exe" and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Expected the native qing-zip GUI with explicit isolated mode")
    describe = debug_binding if args.debug else binding
    build = describe(exe)
    args.out.mkdir(parents=True, exist_ok=False)
    data = dict(complete=False, diagnostic=args.debug, build=build,
                utc=datetime.now(timezone.utc).isoformat(), environment=platform_info(),
                scope="private-desktop functional regression via F6",
                trials=[])
    try:
        cases = {"both": ("archive", "large"), "all": ("archive", "large", "folders")}
        for case in cases.get(args.case, (args.case,)):
            path = args.out / case
            path.mkdir()
            row = {}
            data["trials"].append(row)
            trial(exe, case, path, row, args.expect_dpi)
            print(case, row["count"], "rows verified at", row["window"]["dpi"], "DPI")
        require(digest(exe) == build["sha256"], "Executable changed during the run")
        require(describe(exe) == build, "A worker, library or runtime changed during the run")
        data["complete"] = True
    except Exception as exc:
        data["error"] = repr(exc)
        raise
    finally:
        (args.out / "receipt.json").write_text(
            json.dumps(data, ensure_ascii=False, indent=2, default=str), encoding="utf-8")


if __name__ == "__main__":
    main()
