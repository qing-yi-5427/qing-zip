"""Exercise the F6 file lists with ordinary ZIP and text fixtures on a private desktop."""
from pathlib import Path
import argparse
import json
import time
import zipfile

import win32api
import win32con as wc
import win32gui

from files import Driver, TITLE, debug_binding, until
from files_review import inventory, read_pin
from host import digest, private_app, require, temporary_data
from inputs import WindowInput
from native_access import Access


def drag(gui, side, filename, *, cancel=False, same=False):
    matches = [item for item in gui.access.snapshot()
               if item.role == Access.ENTRY and item.name.startswith(f"{side} {filename} ")]
    require(len(matches) == 1, f"Expected one row for {filename}")
    x, y = gui.access.point(matches[0].name, Access.ENTRY)
    width, height = gui.size()
    dest = width * (.76 if side == "左侧" else .24)
    if same:
        dest = x + 36

    def mouse(msg, flags, xx, yy):
        gui.check()
        require(0 < xx < width and 0 < yy < height, "Pointer left client area")
        pos = win32api.MAKELONG(round(xx * gui.scale), round(yy * gui.scale))
        win32gui.PostMessage(gui.window, msg, flags, pos)
        time.sleep(.045)

    mouse(wc.WM_MOUSEMOVE, 0, x, y)
    mouse(wc.WM_LBUTTONDOWN, wc.MK_LBUTTON, x, y)
    for step in range(1, 11):
        mouse(wc.WM_MOUSEMOVE, wc.MK_LBUTTON, x + (dest-x) * step / 10,
              y + (height * .66-y) * step / 10)
    if cancel:
        gui.key(wc.VK_ESCAPE)
    mouse(wc.WM_LBUTTONUP, 0, dest, height * .66)
    time.sleep(.25)


def exercise(gui, folder, archive):
    original = digest(archive)
    source = folder / "新增.txt"
    exported = folder / "索引.txt"
    expected = {archive.name, source.name}

    def unchanged():
        require({p.name for p in folder.iterdir()} == expected and digest(archive) == original
                and source.read_bytes() == b"add this", "Unexpected change before confirmation")

    gui.access.find("停止并提示", Access.BUTTON)
    gui.snap("01-before")
    drag(gui, "左侧", "索引.txt", same=True)
    gui.access.find("停止并提示", Access.BUTTON)
    unchanged()
    drag(gui, "左侧", "索引.txt", cancel=True)
    gui.access.find("停止并提示", Access.BUTTON)
    unchanged()
    drag(gui, "左侧", "索引.txt")
    gui.access.find("确认复制", Access.BUTTON)
    gui.access.find("解压到另一侧")
    gui.access.find("项目  索引.txt")
    gui.key(wc.VK_RETURN)
    gui.access.find("确认复制", Access.BUTTON)
    unchanged()
    gui.snap("02-confirm")
    gui.click(*gui.access.point("取消", Access.BUTTON))
    unchanged()
    drag(gui, "左侧", "索引.txt")
    gui.click(*gui.access.point("确认复制", Access.BUTTON))
    until(gui.app, lambda: exported.is_file() and exported.read_bytes() == b"index",
          "ZIP to folder did not publish exact bytes")
    require(digest(archive) == original and not (folder / "其他.txt").exists(), "Wrong selection")
    gui.snap("03-extracted")
    # A transfer we performed must refresh the archive's parent even
    # without the two-second external-change watcher.
    gui.click(*gui.access.point("右侧 更多操作", Access.BUTTON))
    gui.click(*gui.access.point("自动刷新", Access.MENU))
    gui.access.find(f"右侧 {archive.name} {archive.stat().st_size} B", Access.ENTRY)
    drag(gui, "右侧", "新增.txt")
    gui.access.find("添加到压缩包")
    gui.access.find("项目  新增.txt")
    gui.access.find("确认复制", Access.BUTTON)
    require(digest(archive) == original, "Archive changed before approval")
    gui.snap("04-add")
    gui.click(*gui.access.point("确认复制", Access.BUTTON))
    until(gui.app, lambda: digest(archive) != original, "Archive was not updated")
    # Both views must have observed our own ZIP rewrite before another gesture.
    gui.access.find("左侧 新增.txt 8 B", Access.ENTRY)
    gui.access.find(f"右侧 {archive.name} {archive.stat().st_size} B", Access.ENTRY, timeout=12)
    gui.info["parent_refresh"] = True
    gui.snap("05-done")
    gui.click(*gui.access.point("停止并提示", Access.BUTTON))
    gui.click(*gui.access.point("替换", Access.MENU))
    gui.access.find("替换", Access.BUTTON)
    if any(i.name == "左侧取消部分选择" for i in gui.access.snapshot()):
        gui.click(*gui.access.point("左侧取消部分选择"))
    gui.click(*gui.access.point("左侧全选"))
    gui.access.find("左侧取消选择")
    before = inventory(folder)
    drag(gui, "左侧", "其他.txt")
    gui.access.find("确认替换", Access.BUTTON)
    gui.access.find("共 3 项，同名时替换")
    gui.access.find("将替换 2 个同名文件。")
    gui.snap("06-multiple")
    gui.click(*gui.access.point("取消", Access.BUTTON))
    require(inventory(folder) == before, "Cancelling a multi-selection changed files")
    drag(gui, "左侧", "其他.txt")
    gui.access.find("确认替换", Access.BUTTON)
    gui.access.find("将替换 2 个同名文件。")
    exported.write_bytes(b"independent edit")
    edited = inventory(folder)
    with read_pin(exported):
        gui.click(*gui.access.point("确认替换", Access.BUTTON))
        gui.access.find("目标位置已发生变化，未执行操作。请刷新后重新确认。", timeout=12)
        gui.snap("07-refused")
        require(inventory(folder) == edited, "Stale confirmation changed files")
    gui.info.update(multiple=True, reviewed=True, stale_refused=True)
    gui.info.update(cancel=True, explicit_confirmation=True, zip_export=True, zip_add=True)


def run(exe, out, info):
    with temporary_data() as root:
        folder = root / "双栏"
        folder.mkdir()
        path = folder / "材料.zip"
        (folder / "新增.txt").write_bytes(b"add this")
        with zipfile.ZipFile(path, "x") as z:
            z.writestr("其他.txt", b"keep")
            z.writestr("索引.txt", b"index")
        with private_app(exe, [path], root / "profile", info) as app:
            main = app.hwnd(45, lambda h: path.name in win32gui.GetWindowText(h))
            WindowInput(app, main).key(wc.VK_F6)
            hwnd = app.hwnd(15, lambda h: h != main and win32gui.GetWindowText(h) == TITLE)
            gui = Driver(app, hwnd, out, info)
            try:
                exercise(gui, folder, path)
            except Exception:
                gui.snap("failure")
                print([item.name for item in gui.access.snapshot()][:42])
                raise
            gui.check()
            win32gui.PostMessage(hwnd, wc.WM_CLOSE, 0, 0)
            until(app, lambda: hwnd not in app.windows(), "Close F6")
        require({f.name for f in folder.iterdir()} == {"新增.txt", "材料.zip", "索引.txt"},
                "Unexpected output names")
        require((folder / "新增.txt").read_bytes() == b"add this"
                and (folder / "索引.txt").read_bytes() == b"independent edit", "Wrong local bytes")
        with zipfile.ZipFile(path) as z:
            require(len(z.infolist()) == 3 and {n: z.read(n) for n in z.namelist()} == {
                "其他.txt": b"keep", "索引.txt": b"index", "新增.txt": b"add this"}, "Wrong ZIP bytes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    exe = args.candidate.resolve(strict=True)
    require(exe.name == "qing-zip.exe" and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Use an isolated native build")
    args.out.mkdir(parents=True, exist_ok=False)
    report = dict(complete=False, binding=debug_binding(exe), captures={})
    try:
        run(exe, args.out, report)
        report["complete"] = True
    finally:
        (args.out / "receipt.json").write_text(json.dumps(report, indent=2), encoding="utf8")
