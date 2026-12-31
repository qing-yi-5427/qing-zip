"""Exercise the F6 file lists with ordinary ZIP and text fixtures on a private desktop."""
from pathlib import Path
import argparse
import hashlib
import json
import os
import re
import time
import zipfile

import win32api
import win32con as wc
import win32gui

from files import Driver, TITLE, capture, debug_binding, until
from files_review import inventory, read_pin
from host import digest, private_app, require, temporary_data
from inputs import WindowInput
from native_access import Access


def drag(gui, side, filename, *, cancel=False, same=False):
    matches = [item for item in gui.access.snapshot()
               if item.role == Access.ENTRY and (item.name.startswith(f"{side} {filename} ")
                   or item.name.strip() == f"{side} {filename}")]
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
    # Review only. Never confirm the move or exercise transactional cleanup.
    prior = inventory(folder)
    gui.click(*gui.access.point("右侧 新增.txt 8 B", Access.ENTRY))
    gui.key(wc.VK_F6)
    gui.access.find("移动到压缩包")
    gui.access.find("项目  新增.txt")
    gui.access.find("移动会移除已成功迁移的来源项目，请确认目标位置。")
    gui.access.find("确认移动", Access.BUTTON)
    gui.snap("03-move-review")
    gui.key(wc.VK_ESCAPE)
    gui.access.find("停止并提示", Access.BUTTON)
    require(inventory(folder) == prior, "Cancelling move changed a file or its identity")
    gui.info["move_review_cancelled"] = True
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
    # ReplaceFileW can briefly vacate the target path. Wait for the refreshed
    # member before opening the new ZIP, then require the exact contents.
    gui.access.find("左侧 新增.txt 8 B", Access.ENTRY, timeout=12)
    require(digest(archive) != original, "Archive was not updated")
    with zipfile.ZipFile(archive) as updated:
        require(len(updated.infolist()) == 3 and {n: updated.read(n) for n in updated.namelist()}
                == {"其他.txt": b"keep", "索引.txt": b"index", "新增.txt": b"add this"},
                "Refreshed archive does not contain the approved bytes")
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


def pair(gui, folder, source, target):
    original = inventory(folder)
    gui.access.find("停止并提示", Access.BUTTON)
    gui.click(*gui.access.point(f"右侧 {target.name} {target.stat().st_size} B", Access.ENTRY))
    gui.key(wc.VK_RETURN)
    gui.access.find("右侧 原有.txt 4 B", Access.ENTRY)
    gui.click(*gui.access.point("左侧 索引.txt 5 B", Access.ENTRY))
    require(not any(i.name == "移动" for i in gui.access.snapshot()), "Archive move exposed")
    gui.key(wc.VK_F6)
    gui.access.find("暂不支持移动压缩包内的源项目，请使用复制。")
    gui.snap("01-move-refused")
    require(inventory(folder) == original, "Unsupported move changed a ZIP")
    drag(gui, "左侧", "索引.txt")
    gui.access.find("复制压缩包内容")
    gui.access.find("确认复制", Access.BUTTON)
    gui.snap("02-copy")
    gui.click(*gui.access.point("取消", Access.BUTTON))
    require(inventory(folder) == original, "Cancel changed a ZIP")
    drag(gui, "左侧", "索引.txt")
    gui.click(*gui.access.point("确认复制", Access.BUTTON))
    gui.access.find("右侧 索引.txt 5 B", Access.ENTRY, timeout=12)
    gui.snap("03-copied")
    after = inventory(folder)
    gui.click(*gui.access.point("停止并提示", Access.BUTTON))
    gui.click(*gui.access.point("跳过", Access.MENU))
    gui.access.find("跳过", Access.BUTTON)
    drag(gui, "左侧", "索引.txt")
    gui.click(*gui.access.point("确认复制", Access.BUTTON))
    until(gui.app, lambda: any("已跳过 1 个同名项目，压缩包未修改。" in i.name
                               for i in gui.access.snapshot()), "Missing skip receipt", timeout=8)
    gui.snap("04-skipped")
    require(inventory(folder) == after, "Skipping duplicate rewrote a ZIP")
    if any(i.name == "左侧取消部分选择" for i in gui.access.snapshot()):
        gui.click(*gui.access.point("左侧取消部分选择"))
    gui.click(*gui.access.point("左侧全选"))
    gui.access.find("左侧取消选择")
    drag(gui, "左侧", "其他.txt")
    gui.click(*gui.access.point("确认复制", Access.BUTTON))
    gui.access.find("右侧 其他.txt 4 B", Access.ENTRY, timeout=12)
    until(gui.app, lambda: any("已写入 1 项，跳过 1 个同名项目。" in i.name
                               for i in gui.access.snapshot()), "Missing partial receipt", timeout=5)
    gui.snap("05-partial")
    after = inventory(folder)
    # The right pane remembers the local directory from before we entered
    # the archive. The left pane opened directly from the workbench.
    gui.click(*gui.access.point("右侧 回到本地文件夹  Alt+↑", Access.BUTTON))
    gui.access.find(f"右侧 {target.name} {target.stat().st_size} B", Access.ENTRY)
    gui.click(*gui.access.point("左侧 索引.txt 5 B", Access.ENTRY))
    gui.key(wc.VK_BACK)
    gui.access.find(f"左侧 {source.name} {source.stat().st_size} B", Access.ENTRY)
    gui.access.find(f"右侧 {target.name} {target.stat().st_size} B", Access.ENTRY)
    gui.snap("06-return-local")
    require(inventory(folder) == after, "Leaving archive roots changed the files")
    gui.info.update(unsupported_move=True, cancelled=True, archive_copy=True,
                    skipped=True, partial=True, returned_to_local=True)


def interrupt_export(gui, folder, path, data):
    """Cancel only after a real destination exists. Check the count against disk."""
    before = digest(path)
    gui.access.find("左侧全选")
    gui.click(*gui.access.point("左侧全选"))
    gui.access.find("左侧取消选择")
    drag(gui, "左侧", "doc-0000.txt")
    gui.input.click(*gui.access.point("确认复制", Access.BUTTON))
    first = folder/"doc-0000.txt"
    until(gui.app, first.is_file, "No published file before cancellation", timeout=60)
    gui.input.click(*gui.access.point("取消", Access.BUTTON))
    gui.access.find("详情", Access.BUTTON, timeout=30)
    gui.snap("01-cancelled")
    gui.click(*gui.access.point("详情", Access.BUTTON))
    gui.access.find("操作详情")
    lines = [item.name for item in gui.access.snapshot()]
    require("本次请求" in lines and f"来源  {path}" in lines and f"目标  {folder}" in lines,
            "Missing original transfer locations")
    require(f"共 {len(data)} 项，同名时停止并提示" in lines, "Missing selection or policy")
    gui.snap("02-details")
    gui.key(wc.VK_ESCAPE)
    written = {p.name: p.read_bytes() for p in folder.iterdir() if p != path}
    require(0 < len(written) < len(data) and digest(path) == before, "No partial cancellation")
    require(all(data.get(name) == body for name, body in written.items()), "Invalid output")
    summary = next((s for s in lines if s.startswith("已取消操作。")), "")
    count = re.search(r"已(?:写入|复制) *(\d+) *个文件", summary)
    require(count and int(count[1]) == len(written), f"Wrong receipt for {len(written)} files: {summary}")
    pending = [s.removeprefix("待核对：") for s in lines if s.startswith("待核对：")]
    require(len(pending) == int("未能确认完整性" in summary), "Missing or extra verification detail")
    for target in pending:
        # The engine may report the extended form of the absolute Windows path.
        item = Path(target)
        require(item.is_absolute() and item.name in written and item.samefile(folder/item.name),
                f"Wrong verification target: {target!r}")
    gui.info.update(original=before, files=len(written), pending=pending, summary=summary)
    return written


def copy_conflict(gui, folder, before):
    gui.click(*gui.access.point("停止并提示", Access.BUTTON))
    gui.click(*gui.access.point("保留两份", Access.MENU))
    gui.access.find("保留两份", Access.BUTTON)
    drag(gui, "左侧", "索引.txt")
    gui.access.find("共 1 项，同名时保留两份")
    gui.click(*gui.access.point("确认复制", Access.BUTTON))
    gui.access.find("详情", Access.BUTTON, timeout=15)
    # Read the actual new entry, never predict a conflict suffix.
    after = inventory(folder)
    added = set(after) - set(before)
    require(len(added) == 1 and all(after.get(k) == v for k, v in before.items()),
            "Keep both modified existing data or returned extra files")
    saved = folder / added.pop()
    require(saved.parent == folder and saved.read_bytes() == b"index", "Wrong published content")
    gui.access.find(f"已解压 1 个文件。  {saved.name}")
    gui.snap("01-filename")
    gui.click(*gui.access.point("详情", Access.BUTTON))
    gui.access.find(f"保存到  {saved}")
    gui.access.find("项目  索引.txt")
    gui.snap("02-path")
    gui.key(wc.VK_ESCAPE)
    gui.click(*gui.access.point("定位结果", Access.BUTTON))
    row = f"右侧 {saved.name} 5 B"

    def selected():
        snapshot = gui.access.snapshot()
        return (any(r.name == row and r.role == Access.ENTRY and r.focus for r in snapshot)
                and any(r.name.startswith("右侧，") and r.name.endswith("已选 1 项") for r in snapshot))

    until(gui.app, selected, "Locate the actual renamed copy")
    gui.snap("03-located")
    gui.click(*gui.access.point("右侧 新增.txt 8 B", Access.ENTRY))
    gui.key(wc.VK_TAB)
    gui.key(wc.VK_APPS)
    gui.access.find("定位结果", Access.MENU)
    gui.key(wc.VK_END)
    def focused_in_left():
        return any(item.role == Access.MENU and item.name == "定位结果" and item.focus
                   and 0 < item.rect[2] <= gui.size()[0]*gui.scale/2
                   for item in gui.access.snapshot())

    until(gui.app, focused_in_left, "Keyboard menu missed the active left pane", timeout=4)
    gui.snap("03-keyboard")
    gui.key(wc.VK_UP)
    gui.key(wc.VK_RETURN)
    gui.access.find(f"保存到  {saved}")
    gui.key(wc.VK_ESCAPE)
    gui.key(wc.VK_APPS)
    gui.access.find("定位结果", Access.MENU)
    gui.key(wc.VK_END)
    gui.key(wc.VK_RETURN)
    until(gui.app, selected, "Keyboard location of the actual result")
    gui.info["keyboard_location"] = True
    # Preserve the original bytes, then give its old name to an unrelated
    # file of the same size. The receipt must not highlight the new object.
    stamp = saved.stat().st_mtime_ns
    previous = folder / "之前的结果.txt"
    saved.rename(previous)
    with saved.open("xb") as stream:
        stream.write(b"other")
    os.utime(saved, ns=(saved.stat().st_atime_ns, stamp))
    require(saved.stat().st_mtime_ns == stamp, "Fixture timestamp differs")
    gui.click(*gui.access.point("定位结果", Access.BUTTON))
    warning = "右侧 结果文件已更改或无法确认，未定位。请核对目标文件夹。"
    gui.access.find(warning)
    until(gui.app, lambda: any(r.name.startswith("右侧，") and r.name.endswith("已选 0 项")
                               for r in gui.access.snapshot()), "Replacement inherited selection", timeout=4)
    require(not selected(), "Location selected a different file")
    gui.snap("04-invalidated")
    gui.click(*gui.access.point("右侧 新增.txt 8 B", Access.ENTRY))
    gui.click(*gui.access.point("定位结果", Access.BUTTON))
    gui.access.find(warning)
    until(gui.app, lambda: any(r.name == "右侧 新增.txt 8 B" and r.focus for r in gui.access.snapshot()),
          "Lost the independent selection", timeout=4)
    gui.info["same_timestamp_refused"] = True
    gui.snap("04-replaced")
    # Exercise both root button layouts with the same accessible shortcut.
    label = "左侧 回到本地文件夹  Alt+↑"
    for width, wide in ((980, True), (820, False)):
        gui.input.resize(round(width * gui.scale), round(560 * gui.scale))

        def resized():
            for item in gui.access.snapshot():
                if item.name == label and item.role == Access.BUTTON:
                    left, _, right, _ = item.rect
                    return abs(gui.size()[0] - width) < 2 and ((right-left) > 60*gui.scale) == wide
            return False

        until(gui.app, resized, "Archive root label layout")
        gui.access.point("左侧 更多操作", Access.BUTTON)
        gui.snap("05-wide" if wide else "06-compact")
    gui.click(*gui.access.point(label, Access.BUTTON))
    source = folder / "材料.zip"
    gui.access.find(f"左侧 {source.name} {source.stat().st_size} B", Access.ENTRY)
    gui.info["compact_root_return"] = True
    current = inventory(folder)
    require(saved.read_bytes() == b"other" and previous.read_bytes() == b"index"
            and all(current.get(k) == v for k, v in before.items())
            and len(current) == len(before) + 2, "Location changed the files")
    gui.info.update(saved_name=saved.name, originals_unchanged=True,
                    renamed_copy_located=True, replacement_refused=True)
    return current


def measure_transfer(gui, folder, name):
    # File creation alone cannot establish successful completion. Observe
    # both meters on the owned window, followed by the verified receipt.
    gui.access.find("左侧全选")
    drag(gui, "左侧", name)
    gui.input.click(*gui.access.point("确认复制", Access.BUTTON))
    samples = gui.info["progress"] = {}
    for phase, frame in (("复制当前文件", "01-copy"), ("复验写入的文件", "02-verify")):
        def visible():
            items = gui.access.snapshot()
            if any(i.name == "定位结果" for i in items):
                raise RuntimeError(f"Receipt before observing {phase}")
            if not any(i.name == phase and i.role == gui.access.api.UIA_ProgressBarControlTypeId
                       for i in items):
                return False
            for item in items:
                if phase in item.name and name in item.name and "/ 384.0 MB" in item.name:
                    percent = re.search(r"(\d+)%$", item.name)
                    require(percent and 0 <= int(percent[1]) < 100, "Premature completion")
                    samples[phase] = item.name
                    return True
            return False

        until(gui.app, visible, phase, timeout=90)
        capture(gui.app, gui.window, gui.out, frame, gui.info)
    gui.access.find("定位结果", Access.BUTTON, timeout=60)
    gui.snap("03-complete")


def locate_batch(gui, folder, before):
    gui.click(*gui.access.point("停止并提示", Access.BUTTON))
    gui.click(*gui.access.point("保留两份", Access.MENU))
    gui.access.find("保留两份", Access.BUTTON)
    gui.click(*gui.access.point("左侧全选"))
    gui.access.find("左侧取消选择")
    drag(gui, "左侧", "其他.txt")
    gui.access.find("共 2 项，同名时保留两份")
    gui.click(*gui.access.point("确认复制", Access.BUTTON))
    gui.access.find("已解压 2 个文件。", timeout=15)
    gui.access.find("定位结果", Access.BUTTON)
    actual = inventory(folder)
    added = set(actual) - set(before)
    require(len(added) == 2 and "其他.txt" in added and
            all(actual.get(k) == v for k, v in before.items()), "Unexpected copy results")
    renamed = folder / (added - {"其他.txt"}).pop()
    require(renamed.read_bytes() == b"index" and (folder/"其他.txt").read_bytes() == b"keep",
            "Incorrect outputs")
    gui.click(*gui.access.point("右侧 搜索  Ctrl+F", Access.BUTTON))
    gui.input.text("zip")  # Hide both outputs, leaving only the source archive.
    gui.access.find("右侧，1 项，已选 0 项")
    gui.key(wc.VK_RETURN)
    gui.snap("01-filter")
    gui.click(*gui.access.point("定位结果", Access.BUTTON))
    gui.access.find("右侧，5 项，已选 2 项")
    gui.snap("02-selected")
    # An unrelated selection must survive failed revalidation of either member.
    gui.click(*gui.access.point("右侧 新增.txt 8 B", Access.ENTRY))
    stamp = renamed.stat().st_mtime_ns
    prior = folder/"保留副本.txt"
    renamed.rename(prior)
    with renamed.open("xb") as file:
        file.write(b"other")
    os.utime(renamed, ns=(renamed.stat().st_atime_ns, stamp))
    require(renamed.stat().st_mtime_ns == stamp, "Bad replacement timestamp")
    changed = inventory(folder)
    gui.click(*gui.access.point("定位结果", Access.BUTTON))
    gui.access.find("右侧 结果文件已更改或无法确认，未定位。请核对目标文件夹。")
    gui.access.find("右侧，6 项，已选 1 项")
    require(any(i.name == "右侧 新增.txt 8 B" and i.focus for i in gui.access.snapshot()),
            "Partial location discarded the independent selection")
    gui.snap("03-invalid")
    require(inventory(folder) == changed and prior.read_bytes() == b"index",
            "Invalid location changed data")
    gui.info.update(batch_located=True, renamed=renamed.name, stale_batch_refused=True)
    return changed


def run(exe, out, info, archive_pair=False, interrupt=False, keep_both=False, progress=False,
        batch=False):
    with temporary_data() as root:
        folder = root / "双栏"
        folder.mkdir()
        path = folder / "材料.zip"
        if progress:
            member = "普通大文件.bin"
            block = bytes(range(256)) * 4096
            expected = hashlib.sha256()
            with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_STORED) as z:
                with z.open(member, "w") as dest:
                    for _ in range(384):
                        dest.write(block)
                        expected.update(block)
            original = digest(path)
        elif interrupt:
            data = {f"doc-{i:04}.txt": f"item {i}:".encode()*350 for i in range(2200)}
            with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED) as z:
                for name, body in data.items():
                    z.writestr(name, body)
        else:
            (folder / "新增.txt").write_bytes(b"add this")
            with zipfile.ZipFile(path, "x") as z:
                z.writestr("其他.txt", b"keep")
                z.writestr("索引.txt", b"index")
        if keep_both or batch:
            (folder/"索引.txt").write_bytes(b"existing")
            prior = inventory(folder)
        if archive_pair:
            target = folder / "接收.zip"
            with zipfile.ZipFile(target, "x") as z:
                z.writestr("原有.txt", b"keep")
            before = digest(path)
        with private_app(exe, [path], root / "profile", info) as app:
            main = app.hwnd(45, lambda h: path.name in win32gui.GetWindowText(h))
            WindowInput(app, main).key(wc.VK_F6)
            hwnd = app.hwnd(15, lambda h: h != main and win32gui.GetWindowText(h) == TITLE)
            gui = Driver(app, hwnd, out, info)
            try:
                if progress:
                    measure_transfer(gui, folder, member)
                elif interrupt:
                    written = interrupt_export(gui, folder, path, data)
                elif batch:
                    published = locate_batch(gui, folder, prior)
                elif keep_both:
                    published = copy_conflict(gui, folder, prior)
                elif archive_pair:
                    pair(gui, folder, path, target)
                else:
                    exercise(gui, folder, path)
            except Exception:
                gui.snap("failure")
                print([item.name for item in gui.access.snapshot()][:42])
                raise
            gui.check()
            win32gui.PostMessage(hwnd, wc.WM_CLOSE, 0, 0)
            until(app, lambda: hwnd not in app.windows(), "Close F6")
        if progress:
            require(set(folder.iterdir()) == {path, folder/member} and digest(path) == original,
                    "Extra file or source changed")
            with (folder/member).open("rb") as stream:
                actual = hashlib.file_digest(stream, "sha256").hexdigest()
            require(actual == expected.hexdigest(), "Published bytes differ")
            info.update(verified_sha256=actual, source_unchanged=True)
            return
        if keep_both or batch:
            require(inventory(folder) == published, "Output changed after closing")
            return
        if interrupt:
            check = {p.name: p.read_bytes() for p in folder.iterdir() if p != path}
            require(check == written and digest(path) == info["original"], "Files changed after close")
            return
        if archive_pair:
            require(digest(path) == before and set(folder.iterdir()) == {
                target, path, folder / "新增.txt"}, "Unexpected ZIP or folder change")
            require((folder / "新增.txt").read_bytes() == b"add this", "Local bytes changed")
            with zipfile.ZipFile(target) as z:
                require(len(z.infolist()) == 3 and {n: z.read(n) for n in z.namelist()} == {
                    "原有.txt": b"keep", "索引.txt": b"index", "其他.txt": b"keep"}, "Unexpected target ZIP contents")
            return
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
    cases = parser.add_mutually_exclusive_group()
    cases.add_argument("--pair", action="store_true")
    cases.add_argument("--keep-both", action="store_true")
    cases.add_argument("--interrupt", action="store_true")
    cases.add_argument("--progress", action="store_true")
    parser.add_argument("--batch", action="store_true")
    args = parser.parse_args()
    exe = args.candidate.resolve(strict=True)
    require(exe.name == "qing-zip.exe" and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Use an isolated native build")
    args.out.mkdir(parents=True, exist_ok=False)
    report = dict(complete=False, binding=debug_binding(exe), captures={})
    try:
        run(exe, args.out, report, args.pair, args.interrupt, args.keep_both, args.progress, args.batch)
        report["complete"] = True
    finally:
        (args.out / "receipt.json").write_text(json.dumps(report, indent=2), encoding="utf8")
