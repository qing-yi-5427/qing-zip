"""Exercise native controls and real file outcomes on a disposable Win32 desktop.

All paths and user settings are created here. No installation, association,
clipboard, external editor, Recycle Bin, alternate stream or TxF operations.
A successful render check means a screenshot exists for review. File checks
below are independent of window titles and screenshots.
"""
from __future__ import annotations

import argparse
from contextlib import contextmanager
import ctypes
from functools import wraps
import hashlib
import os
from io import BytesIO
from pathlib import Path
import time
import traceback
import zipfile

import win32api
import win32con as wc
import win32gui

from host import functional_capture, private_app, require, temporary_data, display_modes
from inputs import WindowInput
from native_access import Access
from workbench_record import Checkpoints, save_image

ROOT = Path(__file__).resolve().parents[2]
TEXT = "青栀设计 · 交付资料\r\n版本 2026 / qing-zip\nRésumé · 文件说明\n".encode("utf8") * 22
KEY = "Fixture-2026-LocallyCreated"
PNG = ROOT / "assets/qing-zip.png"


def cached_observation(read):
    """Retry UIA element invalidation only. Never decorate input, clicks or actions."""
    @wraps(read)
    def observe(window, *args, **kwargs):
        return window.ax.read_fragment(lambda: read(window, *args, **kwargs), record=window.record)
    return observe


def archive(contents: dict[str, bytes]):
    stream = BytesIO()
    with zipfile.ZipFile(stream, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in contents.items():
            z.writestr(name, data)
    return stream.getvalue()


def same_archive(file, expected):
    with zipfile.ZipFile(file) as z:
        files = [n for n in z.namelist() if not n.endswith("/")]
        require(len(files) == len(expected) and set(files) == set(expected), f"ZIP entries differ: {files}")
        require(z.testzip() is None, "CRC mismatch")
        for name in files:
            require(z.read(name) == expected[name], f"Unexpected data in {name}")
    return True


def same_tree(directory, expected):
    files = {p.relative_to(directory).as_posix(): p.read_bytes()
             for p in directory.rglob("*") if p.is_file()}
    require(files == expected, f"Output tree differs: {list(files)[:30]}")
    return True


def hosted_scratch(root):
    hosted = (os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
              and os.environ.get("RUNNER_OS") == "Windows"
              and os.environ.get("RUNNER_ARCH") == "X64"
              and os.environ.get("QING_ZIP_ISOLATED") == "1"
              and os.environ.get("GITHUB_WORKSPACE")
              and os.path.samefile(os.environ["GITHUB_WORKSPACE"], ROOT)
              and root.parent == ROOT / "evidence" / "scratch")
    return bool(hosted)


def until(check, detail, timeout=10):
    end = time.monotonic() + timeout
    error = None
    while time.monotonic() < end:
        try:
            if check():
                return
        except (RuntimeError, AssertionError, PermissionError, FileNotFoundError, zipfile.BadZipFile) as exc:
            error = exc
        time.sleep(.04)
    raise TimeoutError(f"{detail}: {error}")


def capture(app, hwnd, path, report, access=None):
    """Bind every capture, including auxiliary and baseline windows, to its owning run."""
    image, rejected = functional_capture(app, hwnd)
    save_image(path, image)
    shot = dict(image=path.name, sha256=hashlib.sha256(path.read_bytes()).hexdigest(),
                client=app.info(hwnd)["client"])
    if rejected:
        shot["black_band_frames"] = rejected
    if access is not None:
        items = access.snapshot()
        shot.update(controls=len(items), focused=[i.name for i in items if i.focus])
    report.setdefault("captures", []).append(shot)
    return shot


def functional_clock():
    """Sample desktop composition before a functional suite, outside the app.

    GPUI services a pending mouse focus change on paint. On a throttled
    desktop DwmFlush can block a quarter second even at a reported 160 Hz.
    WM_CHAR posted directly by a fixture has no preceding key dispatch.
    """
    flush = ctypes.WinDLL("dwmapi").DwmFlush
    flush.argtypes = ()
    flush.restype = ctypes.c_long
    samples = []
    for _ in range(3):
        start = time.perf_counter()
        require(flush() == 0, "Cannot sample desktop composition")
        samples.append(round((time.perf_counter() - start) * 1000, 3))
    # One or two warm-up calls may return in a few milliseconds even if
    # subsequent calls run at ~250 ms. Keep each actual observation.
    tick = max(samples)
    return dict(dwm_ms=samples, floor_ms=min(round(tick * 1.35), 500) if tick >= 60 else 0)


class Window:
    # launch() in paired benchmarks and direct WindowInput bursts do not
    # participate in functional pacing. Only main() enables this floor.
    functional_delay = 0.

    def __init__(self, app, out, record):
        self.app = app
        self.hwnd = app.hwnd()
        self.input = WindowInput(app, self.hwnd)
        self.ax = Access(app, self.hwnd)
        self.out = out
        self.record = record
        self.record.update(window=app.info(self.hwnd), actions=[], captures=[])

    def button(self, text, role=None):
        x, y = self.ax.point(text, role)
        self.input.click(x, y)
        self.record["actions"].append([text, x, y])
        time.sleep(max(.09, self.functional_delay))

    def key(self, key):
        self.input.key(key)
        self.record["actions"].append(["vk", key])
        time.sleep(max(.08, self.functional_delay))

    def wheel(self, steps, x=None, y=None):
        _, _, width, height = self.app.info(self.hwnd)["client"]
        local = (int(width*.60 if x is None else x*self.input.scale),
                 int(height*.58 if y is None else y*self.input.scale))
        require(0 <= local[0] < width and 0 <= local[1] < height, "Wheel point outside client")
        point = win32api.MAKELONG(*win32gui.ClientToScreen(self.hwnd, local))
        wparam = win32api.MAKELONG(0, (-120 if steps > 0 else 120) & 65535)
        for _ in range(abs(steps)):
            self.app.check(self.hwnd)
            win32gui.PostMessage(self.hwnd, wc.WM_MOUSEWHEEL, wparam, point)
            time.sleep(.014)
        self.record["actions"].append(["wheel", steps, *local])
        time.sleep(max(.12, self.functional_delay))

    def wait_for(self, text, role=None):
        return self.ax.find(text, role)

    def absent(self, text):
        until(lambda: not any(i.name == text for i in self.ax.snapshot()),
              f"Control {text} still present")

    def shot(self, stem, settle=.15):
        time.sleep(settle)
        file = self.out / (stem + ".png")
        return capture(self.app, self.hwnd, file, self.record, self.ax)

    def submit(self):
        self.key(wc.VK_RETURN)


@contextmanager
def launch(exe, args, profile, out, record, *, accept_exit=False):
    run = {}
    record.setdefault("runs", []).append(run)
    with private_app(exe, args, profile, run, accept_exit=accept_exit) as app:
        w = Window(app, out, run)
        try:
            yield w
        except Exception:
            if app.alive() and win32gui.IsWindow(w.hwnd):
                try:
                    w.shot("failure")
                    run["last_controls"] = [i.name for i in w.ax.snapshot()][:64]
                except Exception:
                    pass
            raise


def browse(exe, root, out, result):
    sample = root / "青栀交付.zip"
    contents = {"说明.txt": TEXT, "标记.png": PNG.read_bytes(), "资料/介绍.md": TEXT,
                "封存/原始.bin": bytes(range(256)), "使用许可.txt": b"unchanged"}
    original = archive(contents)
    sample.write_bytes(original)
    with launch(exe, [sample], root/"profile", out, result) as w:
        w.wait_for("说明.txt", Access.ENTRY)
        w.shot("01-list")
        w.button("说明.txt", Access.ENTRY)
        w.key(wc.VK_SPACE)
        w.wait_for("复制文本")
        w.shot("02-preview-text", .55)
        w.key(wc.VK_ESCAPE)
        w.button("标记.png", Access.ENTRY)
        w.key(wc.VK_SPACE)
        w.wait_for("打开原图")
        w.shot("03-preview-image", .6)
        w.key(wc.VK_ESCAPE)
        w.wait_for("说明.txt", Access.ENTRY)
        w.key(wc.VK_ESCAPE)
        w.button("解压到", Access.BUTTON)
        folder = w.wait_for("保存到", Access.EDIT)
        require(folder.focus, "Folder is not the initial keyboard focus")
        require(not any(i.role == Access.ENTRY for i in w.ax.snapshot()), "Hidden list in modal")
        w.shot("04-destination")
        w.button("解压", Access.BUTTON)
        until(lambda: same_tree(root/sample.stem, contents), "Complete extract")
        w.wait_for("说明.txt", Access.ENTRY)
        w.shot("05-extracted")
        w.button("检查", Access.BUTTON)
        time.sleep(.45)
        w.shot("06-test")
    require(original == sample.read_bytes(), "Browse or extract changed the archive")
    same_tree(root/sample.stem, contents)
    result.update(files=len(contents), unchanged=True, comparison="exact names and bytes")


def create(exe, root, out, result):
    folder = root/"项目 A"
    folder.mkdir()
    (folder/"介绍.txt").write_bytes(TEXT)
    (folder/"标记.png").write_bytes(PNG.read_bytes())
    archive_path = root/"项目 A.zip"
    expected = {"项目 A/介绍.txt": TEXT, "项目 A/标记.png": PNG.read_bytes()}
    with launch(exe, ["--compress-folder",folder], root/"profile", out, result) as w:
        w.wait_for("开始压缩")
        w.shot("01-shell")
        w.button("开始压缩")
        until(lambda: same_archive(archive_path, expected), "Create folder ZIP")
        w.wait_for("查看结果")
        w.shot("02-finished")
        w.button("详情")
        w.shot("03-check")
    require((folder/"介绍.txt").read_bytes() == TEXT and (folder/"标记.png").read_bytes() == PNG.read_bytes(),
            "Input bytes changed")
    same_archive(archive_path, expected)
    result.update(files=len(expected), comparison="zipfile CRC, exact names and bytes")


def grouped(exe, root, out, result):
    folder = root/"项目B"
    folder.mkdir()
    text = root/"记录.txt"
    text.write_bytes(TEXT)
    (folder/"值.bin").write_bytes(b"b" * 4096)
    with launch(exe, ["--compress-files", text, folder], root/"profile", out, result) as w:
        w.button("每个来源单独压缩")
        w.button("开始压缩")
        w.wait_for("按计划创建")
        w.shot("01-plan")
        require(not list(root.glob("*.zip")), "Created before confirmation")
        w.button("按计划创建")
        until(lambda: len(list(root.glob("*.zip"))) == 2, "Expected two ZIP files")
        time.sleep(.45)
        w.shot("02-status")
    expected = {"记录.txt": TEXT, "项目B/值.bin": b"b"*4096}
    for path in root.glob("*.zip"):
        with zipfile.ZipFile(path) as z:
            names = [n for n in z.namelist() if not n.endswith("/")]
            require(len(names) == 1, "Unexpected group contents")
            name = names[0]
            require(name in expected and z.read(name) == expected.pop(name), "Wrong source group")
    require(not expected and text.read_bytes() == TEXT, "Grouped sources differ")
    result.update(archives=2, comparison="separate output for each selected source")


def known(exe, root, out, result):
    source = root/"保密资料"
    source.mkdir()
    (source/"已知密码.txt").write_bytes(TEXT)
    path = root/"保密资料.zip"
    profile = root/"profile"
    with launch(exe, ["--compress-folder",source], profile, out, result) as w:
        w.button("设置密码")
        w.button("密码", Access.EDIT)
        w.input.text(KEY)
        w.button("确认密码", Access.EDIT)
        w.input.text(KEY)
        w.button("开始压缩")
        w.wait_for("查看结果")
        w.shot("01-created")
    with zipfile.ZipFile(path) as z:
        require(z.getinfo("保密资料/已知密码.txt").flag_bits & 1, "Created entry is not encrypted")
    before = path.read_bytes()
    # Use a second ordinary directory so no output name can alias the input.
    destination = root/"result"
    destination.mkdir()
    with launch(exe, [path], profile, out, result) as w:
        w.button("解压到", Access.BUTTON)
        require(w.wait_for("保存到").focus, "No destination focus")
        require(str(destination).isascii(), "Fixture destination needs ASCII typing")
        w.input.text(str(destination))
        w.button("密码", Access.EDIT)
        w.input.text(KEY)
        w.button("解压", Access.BUTTON)
        until(lambda: (destination/"保密资料"/"已知密码.txt").read_bytes() == TEXT, "Known-password extract")
        w.shot("02-result")
    require(path.read_bytes() == before, "Encrypted source changed")
    for file in profile.rglob("settings*.json"):
        require(KEY.encode() not in file.read_bytes(), "Credential persisted in settings")
    result.update(encrypted=True, verified=True)


def rewrite(exe, root, out, result):
    sample = root/"条目变更.zip"
    original = {"old.txt": TEXT, "保留.bin": b"\x12\x34"*1024}
    sample.write_bytes(archive(original))
    with launch(exe, [sample], root/"profile", out, result) as w:
        w.button("old.txt", Access.ENTRY)
        w.key(wc.VK_F2)
        require(w.wait_for("包内完整名称", Access.EDIT).focus, "Rename input lacks focus")
        w.input.text("new.txt")
        w.shot("01-rename")
        w.button("保存名称")
        w.wait_for("new.txt", Access.ENTRY)
        expected = {"new.txt": TEXT, "保留.bin": original["保留.bin"]}
        same_archive(sample, expected)
        renamed = sample.read_bytes()
        w.button("new.txt", Access.ENTRY)
        w.key(wc.VK_DELETE)
        w.wait_for("确认删除")
        w.shot("02-delete-review")
        w.key(wc.VK_ESCAPE)
        w.absent("确认删除")
        require(sample.read_bytes() == renamed, "Cancel changed ZIP")
        w.key(wc.VK_DELETE)
        w.button("确认删除")
        until(lambda: same_archive(sample, {"保留.bin": original["保留.bin"]}), "Delete selected member")
        w.wait_for("保留.bin", Access.ENTRY)
        w.shot("03-after")
    result.update(renamed=True, cancelled_preserved=True, deletion_limited_to_selection=True)


def nested(exe, root, out, result):
    sample = root/"外面.zip"
    original = archive({"内层.zip": archive({"内部说明.txt": TEXT}), "外层说明.txt": b"outer"})
    sample.write_bytes(original)
    with launch(exe, [sample], root/"profile", out, result) as w:
        w.button("内层.zip", Access.ENTRY)
        w.submit()
        w.wait_for("内部说明.txt", Access.ENTRY)
        w.shot("01-inner")
        w.key(wc.VK_F4)
        w.wait_for("外层说明.txt", Access.ENTRY)
        w.shot("02-outer")
    require(sample.read_bytes() == original, "Nested browse modified original")
    result.update(outer_intact=True)


def quick(exe, root, out, result):
    sample = root/"多层.zip"
    original = archive({"内层.zip": archive({"内部说明.txt": TEXT}), "外层说明.txt": b"outer"})
    sample.write_bytes(original)
    with launch(exe, ["--quick-extract-keep", sample], root/"profile", out, result) as w:
        w.wait_for("查看结果")
        w.shot("01-quick")
    files = {p.name: p.read_bytes() for p in (root/sample.stem).rglob("*") if p.is_file()}
    require(files == {"外层说明.txt": b"outer", "内部说明.txt": TEXT}, "Unexpected deep output")
    require(sample.read_bytes() == original, "Original changed")
    result.update(original_retained=True, nested_contents_verified=True)


CASES = {fn.__name__: fn for fn in (browse, create, grouped, known, rewrite, nested, quick)}


def main(cases=CASES):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--cases", choices=list(cases), nargs="+", default=list(cases))
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    require(exe.name == "qing-zip.exe", "Expected qing-zip.exe")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    report = dict(binary=exe.name, hash=hashlib.sha256(exe.read_bytes()).hexdigest(),
                  display=display_modes(), clock=functional_clock(), cases={})
    Window.functional_delay = report['clock']['floor_ms'] / 1000
    checkpoints = Checkpoints(out, report, args.cases)
    failed = []
    for name in args.cases:
        area = out/name
        area.mkdir()
        result = report["cases"][name] = {"status":"started"}
        try:
            with temporary_data() as root:
                cases[name](exe, root, area, result)
            result["status"] = "passed"
        except Exception:
            failed.append(name)
            result.update(status="failed", detail=traceback.format_exc())
            print(result["detail"], flush=True)
        checkpoints.save(name, result)
        print(name, result["status"], flush=True)
    checkpoints.finish(report)
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
