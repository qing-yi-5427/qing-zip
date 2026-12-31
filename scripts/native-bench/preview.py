"""Exercise bounded text/image previews in the native app's isolated mode.

Use a trusted x64 native package only. All files are created by this script.
The external viewer is explicitly suppressed by the application in this mode.
No clipboard, file associations, recycle, stream or transaction operations.
"""
from __future__ import annotations

import secrets
import struct
import subprocess
import time
import zipfile
import zlib

import win32con as wc
import win32gui
import win32process

from browser import hashes, title, view
from host import digest, environment
from metrics import job_memory
from native_images import release_cli
from workbench import Access, launch, main, require, until
import workbench_vault as vault

MIB = 1024 * 1024
RED = (209, 49, 56)
GREEN = (41, 176, 104)
BLUE = (38, 101, 211)
VIOLET = (132, 67, 192)


def png(width, height, color):
    """A solid RGB test pattern makes channel swaps and stale tiles observable."""
    def chunk(tag, data):
        return (struct.pack(">I", len(data)) + tag + data +
                struct.pack(">I", zlib.crc32(tag + data)))

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    raster = (b"\0" + bytes(color) * width) * height
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) +
            chunk(b"IDAT", zlib.compress(raster)) + chunk(b"IEND", b""))


def sample(root, name, files):
    path = root / name
    with zipfile.ZipFile(path, "x") as z:
        for member, data in files.items():
            info = zipfile.ZipInfo(member, date_time=(2025, 8, 18, 9, 30, 0))
            z.writestr(info, data, compress_type=zipfile.ZIP_STORED)
    return path


def controls(w):
    return [entry.name for entry in w.ax.snapshot()]


def has(w, fragment):
    until(lambda: any(fragment in n for n in controls(w)), "Missing preview detail " + fragment)


def absent(w, fragment):
    until(lambda: not any(fragment in n for n in controls(w)), "Stale preview detail " + fragment)


def open_readonly(w, name):
    w.button(name, Access.ENTRY)
    w.key(wc.VK_SPACE)
    w.wait_for("解压此项", Access.BUTTON)


def close(w, name):
    w.key(wc.VK_ESCAPE)
    w.wait_for(name, Access.ENTRY)
    w.absent("解压此项")


def encoding(w, current, next_choice):
    w.button("文本编码 " + current)
    w.button(next_choice, Access.MENU)
    w.wait_for("文本编码 " + next_choice)


def text(exe, root, out, result):
    cases = [
        ("a-utf8.txt", "青栀 · 第一行", "utf-8-sig", "UTF-8 BOM", "UTF-8"),
        ("b-gbk.log", "编码验证简体中文", "gbk", "GBK（自动推测）", "简体中文 GBK"),
        ("c-le.md", "小端文本", "utf-16-le", "UTF-16LE BOM", "UTF-16 LE"),
        ("d-be.ini", "大端文本", "utf-16-be", "UTF-16BE BOM", "UTF-16 BE"),
        ("e-latin.cfg", "Résumé — € 12", "cp1252", None, "Windows-1252"),
    ]
    payloads = {}
    for name, label, codec, _, _ in cases:
        bom = {"utf-16-le": b"\xff\xfe", "utf-16-be": b"\xfe\xff"}.get(codec, b"")
        payloads[name] = bom + (label + "\r\nsecond").encode(codec)
    folder = root / "documents"
    folder.mkdir()
    source = sample(folder, "文档.zip", payloads)
    original = digest(source)
    with launch(exe, [source], root / "profile", out, result) as w:
        for index, (name, label, _, detected, forced) in enumerate(cases):
            open_readonly(w, name)
            if detected:
                has(w, label)
                has(w, detected + "    ·    只读预览")
            w.shot(f"{index}-auto")
            if index == 1:
                encoding(w, "自动识别", "UTF-8")
                has(w, "文本编码无法可靠识别")
                absent(w, label)
                w.absent("复制文本")
                w.shot("1-rejected")
                encoding(w, "UTF-8", forced)
            else:
                encoding(w, "自动识别", forced)
            w.wait_for("复制文本", Access.BUTTON)
            has(w, label)
            has(w, "second")
            absent(w, "文本编码无法可靠识别")
            w.shot(f"{index}-forced")
            if index + 1 < len(cases):
                close(w, name)
        # Keep the default folder inside this fixture. Changing the viewer
        # encoding must not transcode the bytes selected for extraction.
        w.button("解压此项", Access.BUTTON)
        w.wait_for("解压当前文件")
        w.shot("5-destination")
        w.button("解压", Access.BUTTON)
        until(lambda: (folder / name).read_bytes() == payloads[name], "Original member bytes", 25)
        w.wait_for(name, Access.ENTRY)
        w.shot("6-extracted")
    require({p.name for p in folder.iterdir()} == {name, source.name}, "Unexpected extracted siblings")
    require(digest(source) == original and (folder / name).read_bytes() == payloads[name],
            "Opening or extracting a text preview changed bytes")
    result.update(encodings=[c[-1] for c in cases], original=original,
                  extracted={name: digest(folder / name)})


def limits(exe, root, out, result):
    first = b"BEGIN-PREFIX\n"
    last = b"\nEND-READABLE-PORTION\n"
    row = b"123456789012345678901234567890123456789012345678901234567890123\n"
    length = 2 * MIB - len(first) - len(last)
    data = first + (row * (length // len(row) + 1))[:length] + last + b"AFTER-PREFIX\n"
    require(data.index(b"AFTER-PREFIX") == 2 * MIB, "Invalid text fixture")
    files = {"a-large.txt": data, "b-not-text.txt": b"file\x00contents",
             "c-unknown.bin": b"unknown", "d-broken.png": b"not an image",
             "e-mislabeled.jpg": png(30, 30, BLUE), "f-over-limit.png": b"x" * (32 * MIB + 1)}
    source = sample(root, "预览边界.zip", files)
    original = digest(source)
    del files
    with launch(exe, [source], root / "profile", out, result) as w:
        open_readonly(w, "a-large.txt")
        has(w, "仅显示开头部分")
        has(w, "BEGIN-PREFIX")
        w.shot("00-prefix")
        w.key(wc.VK_NEXT)
        absent(w, "BEGIN-PREFIX")
        w.key(wc.VK_END)
        has(w, "END-READABLE-PORTION")
        absent(w, "AFTER-PREFIX")
        w.shot("01-end")
        w.key(wc.VK_HOME)
        has(w, "BEGIN-PREFIX")
        close(w, "a-large.txt")
        for index, (name, error) in enumerate([
            ("b-not-text.txt", "二进制控制内容"),
            ("c-unknown.bin", "不支持内嵌预览"),
            ("d-broken.png", "不是受支持的图像文件"),
            ("e-mislabeled.jpg", "图像内容与文件扩展名不一致"),
            ("f-over-limit.png", "32 MiB"),
        ]):
            open_readonly(w, name)
            has(w, error)
            w.absent("复制文本")
            absent(w, "BEGIN-PREFIX")
            w.shot(f"0{index+2}-rejected")
            close(w, name)
        w.button("a-large.txt", Access.ENTRY)
        w.input.key(wc.VK_SPACE)
        w.input.key(wc.VK_ESCAPE)
        w.wait_for("a-large.txt", Access.ENTRY)
        open_readonly(w, "c-unknown.bin")
        time.sleep(.4)
        has(w, "不支持内嵌预览")
        absent(w, "BEGIN-PREFIX")
        w.absent("复制文本")
        w.shot("07-dismissed")
    require(digest(source) == original, "A rejected preview modified its source")
    result.update(original=original, prefix_bytes=2 * MIB, image_input_bytes=32 * MIB + 1)


def encrypted_fixture(exe, root, known):
    member = root / "known.txt"
    marker = "preview authorized fixture"
    member.write_bytes(marker.encode())
    source = root / "known.zip"
    cli = release_cli(exe)
    env = environment(root / "fixture", False, None)
    made = subprocess.run([cli, "create", source, member, "--format", "zip", "--password-stdin"],
                          input=(known + "\n").encode(), cwd=root, env=env, timeout=35,
                          capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW)
    require(made.returncode == 0 and source.is_file(), "Unable to create known-password fixture")
    with zipfile.ZipFile(source) as z:
        require(z.getinfo(member.name).flag_bits & 1, "Expected encrypted text")
    return member, source, marker


def password(exe, root, out, result):
    known = secrets.token_hex(16)
    member, source, marker = encrypted_fixture(exe, root, known)
    profile = root / "profile"
    originals = hashes([member, source])
    with vault.launch(exe, [source], profile, out, result) as w:
        open_readonly(w, member.name)
        prompt = w.wait_for("密码", Access.EDIT)
        require(prompt.focus, "Password field not focused")
        absent(w, marker)
        w.shot("00-protected")
        vault.type_known(w, "密码", known)
        w.submit()
        has(w, marker)
        w.wait_for("复制文本", Access.BUTTON)
        w.button("密码", Access.EDIT)
        # Edit, do not submit the changed value. No captures while filled.
        require(w.wait_for("密码", Access.EDIT).focus, "Secret field lost focus")
        w.key(wc.VK_BACK)
        absent(w, marker)
        w.absent("复制文本")
        close(w, member.name)
        open_readonly(w, member.name)
        w.wait_for("密码", Access.EDIT)
        absent(w, marker)
        w.absent("复制文本")
        close(w, member.name)
        w.shot("01-closed")
    vault.checked(profile, known, False)
    require(hashes([member, source]) == originals, "Known-password input changed")
    result.update(originals=originals, known_password=True)


def changed_source(exe, root, out, result):
    """Change one ordinary disposable fixture, never an archive supplied by the caller."""
    name = "note.txt"
    old, new = "first preview text", "second version of this note"
    source = sample(root, "可修改样本.zip", {name: old.encode()})
    other = sample(root, "更新内容.zip", {name: new.encode()})
    before, after = digest(source), digest(other)
    with launch(exe, [source], root / "profile", out, result) as w:
        open_readonly(w, name)
        has(w, old)
        w.shot("00-original")
        close(w, name)
        require(source.resolve() == root.resolve() / "可修改样本.zip" and digest(source) == before,
                "The isolated input differs from the one just created")
        # Simulate an ordinary write by another program. No replacement,
        # metadata restoration, permissions, special files or stream APIs.
        with source.open("r+b") as output:
            output.write(other.read_bytes())
            output.truncate()
        require(digest(source) == after, "The test fixture did not change")
        open_readonly(w, name)
        has(w, "压缩包已变化或无法确认版本")
        absent(w, old)
        absent(w, new)
        w.absent("复制文本")
        w.shot("01-stale")
        close(w, name)
        refresh(w)
        w.shot("02-reloaded", .5)
        open_readonly(w, name)
        has(w, new)
        absent(w, old)
        w.shot("03-current")
    require(digest(source) == after and digest(other) == after, "Viewer changed the second version")
    result.update(previous_sha256=before, current_sha256=after, stale_rejected=True)


def near(pixel, color):
    return all(abs(got - expected) <= 5 for got, expected in zip(pixel[:3], color))


def color_visible(w, color):
    image = w.app.capture(w.hwnd)
    pixels = image.load()
    hits = 0
    for y in range(0, image.height, 8):
        for x in range(0, image.width, 8):
            hits += near(pixels[x, y], color)
            if hits > 18:
                return True
    return False


def frame(w, width, height, color, label):
    has(w, f"{width} × {height} 像素")
    until(lambda: color_visible(w, color), "Expected decoded pixels for " + label)
    w.shot(label)


def refresh(w):
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("刷新", Access.MENU)


def menu(w):
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("图片预览…", Access.MENU)


def images(exe, root, out, result):
    # The marker is required even for these harmless test rasters. The
    # application must explicitly suppress external viewers on this desktop.
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "An isolated native build is required")
    source = sample(root, "画册.zip", {
        "root.png": png(250, 120, BLUE),
        "B/重复.png": png(172, 145, VIOLET),
        "A/重复.png": png(300, 166, RED),
        "A/第二张.PNG": png(204, 122, GREEN),
        "A/note.txt": b"notes",
    })
    original = digest(source)
    with launch(exe, [source], root / "profile", out, result) as w:
        w.wait_for("A/", Access.ENTRY)
        w.button("A", 50024)  # tree item
        w.wait_for("A/重复.png", Access.ENTRY)
        menu(w)
        has(w, "当前目录优先")
        entries = sorted((i.rect[1], i.name) for i in w.ax.snapshot() if i.role == Access.ENTRY)
        order = [name for _, name in entries]
        require(order == ["A/重复.png", "A/第二张.PNG", "root.png", "B/重复.png"],
                f"Folder priority or original order lost: {order}")
        w.shot("00-folder-first")
        w.button("预览", Access.BUTTON)
        frame(w, 300, 166, RED, "01-first")
        w.key(wc.VK_RIGHT)
        frame(w, 204, 122, GREEN, "02-next")
        w.button("下一张", Access.BUTTON)
        frame(w, 250, 120, BLUE, "03-root")
        w.key(wc.VK_RIGHT)
        frame(w, 172, 145, VIOLET, "04-other-folder")
        w.key(wc.VK_RIGHT)
        frame(w, 300, 166, RED, "05-wrapped")
        w.button("上一张", Access.BUTTON)
        frame(w, 172, 145, VIOLET, "06-previous")
        w.key(wc.VK_ESCAPE)
        has(w, "当前目录优先")
        w.button("预览", Access.BUTTON)
        frame(w, 172, 145, VIOLET, "06-reopened")
        w.key(wc.VK_ESCAPE)
        has(w, "当前目录优先")
        w.key(wc.VK_ESCAPE)
        w.button("A/第二张.PNG", Access.ENTRY)
        menu(w)
        frame(w, 204, 122, GREEN, "07-direct-selection")
        absent(w, "当前目录优先")
        w.button("打开原图", Access.BUTTON)
        has(w, "隔离模式未调用外部查看器")
        w.shot("08-guard")
        close(w, "A/第二张.PNG")
        w.key(wc.VK_RETURN)
        has(w, "改用内嵌预览")
        frame(w, 204, 122, GREEN, "09-enter")
        close(w, "A/第二张.PNG")
        open_readonly(w, "A/重复.png")
        frame(w, 300, 166, RED, "10-space")
        absent(w, "改用内嵌预览")
    require(digest(source) == original, "Viewing images changed the archive")
    require(not list((root / "profile").rglob("PreviewFiles")), "Unexpected exported original")
    result.update(original=original, order=order, external_viewer="blocked by isolation")


def tile_matches(w, name, color):
    items = [i for i in w.ax.snapshot() if i.role == Access.ENTRY and i.name == name]
    if len(items) != 1:
        return False
    left, top, right, bottom = items[0].rect
    outer = win32gui.GetWindowRect(w.hwnd)
    origin = win32gui.ClientToScreen(w.hwnd, (0, 0))
    x = round((left + right) / 2 + origin[0] - outer[0])
    y = round(top + (bottom - top) * .39 + origin[1] - outer[1])
    image = w.app.capture(w.hwnd)
    return (0 <= x < image.width and 0 <= y < image.height
            and near(image.getpixel((x, y)), color))


def tile(w, name, color, label):
    until(lambda: tile_matches(w, name, color), "Wrong or missing tile pixels: " + name, 15)
    w.shot(label)


def grid(exe, root, out, result):
    shared, end = "01-同名.png", "99-final.png"
    files = {"00-broken.png": b"broken", shared: png(160, 96, RED)}
    for i in range(121):
        files[f"20-{i:03d}.png"] = png(200, 200, (45 + i, 104, 135))
    files[end] = png(170, 112, VIOLET)
    paths = [sample(root, "图库.zip", files), sample(root, "另一图库.zip", {
        shared: png(160, 96, GREEN), "cover.txt": b"other archive"})]
    before = hashes(paths)
    memory = {}
    with launch(exe, paths, root / "profile", out, result) as w:
        w.wait_for(paths[1].name, Access.TAB)
        w.button(paths[0].name, Access.TAB)
        title(w, paths[0].name)
        view(w, "大图标")
        has(w, "缩略图不可用")
        tile(w, shared, RED, "00-first-and-error")
        # Inspect a lower row before scrolling. A successful first batch
        # alone would not exercise the queue that fetches later tiles.
        _, _, _, bottom = win32gui.GetClientRect(w.hwnd)
        lower = [i.name for i in w.ax.snapshot() if i.role == Access.ENTRY
                 and i.name.startswith("20-") and i.rect[3] < bottom - 40*w.input.scale]
        require(len(lower) > 6, "Expected at least one full follow-up batch")
        tail = max(lower)
        tile(w, tail, (45 + int(tail[3:6]), 104, 135), "00-later-batch")
        w.button(shared, Access.ENTRY)
        w.key(wc.VK_END)
        tile(w, end, VIOLET, "01-last")
        w.key(wc.VK_HOME)
        tile(w, shared, RED, "02-home")
        memory["before"] = job_memory(w.app)
        w.app.check(w.hwnd)
        win32gui.PostMessage(w.hwnd, wc.WM_SYSCOMMAND, wc.SC_MINIMIZE, 0)
        until(lambda: win32gui.IsIconic(w.hwnd), "Owned window did not minimize")
        time.sleep(.3)
        memory["minimized"] = job_memory(w.app)
        # A minimized window can be smaller than the host's enumeration
        # threshold. Verify this exact HWND and process before restoring.
        require(w.app.alive() and win32gui.IsIconic(w.hwnd)
                and win32process.GetWindowThreadProcessId(w.hwnd)[1] == w.app.pid,
                "Minimized window owner changed")
        win32gui.PostMessage(w.hwnd, wc.WM_SYSCOMMAND, wc.SC_RESTORE, 0)
        until(lambda: not win32gui.IsIconic(w.hwnd), "Owned window did not restore")
        tile(w, shared, RED, "03-restored")
        memory["restored"] = job_memory(w.app)
        w.button(paths[1].name, Access.TAB)
        title(w, paths[1].name)
        view(w, "大图标")
        tile(w, shared, GREEN, "04-same-name-new-source")
        absent(w, "缩略图不可用")
        w.button(paths[0].name, Access.TAB)
        title(w, paths[0].name)
        tile(w, shared, RED, "05-returned")
        has(w, "缩略图不可用")
        refresh(w)
        w.wait_for(shared, Access.ENTRY)
        tile(w, shared, RED, "06-refreshed")
        view(w, "详细信息")
        w.wait_for("按名称排序", Access.BUTTON)
        absent(w, "缩略图不可用")
        w.shot("07-details")
    require(hashes(paths) == before, "Thumbnail rendering altered an archive")
    result.update(originals=before, count=len(files), process_tree_memory=memory)


if __name__ == "__main__":
    cases = (text, limits, images, grid, changed_source)
    raise SystemExit(main({**{fn.__name__: fn for fn in cases},
                           "password": vault.protected(password)}))
