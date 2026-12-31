"""Regular ZIP preview regression: metadata CRCs, descriptor fallback, cache eviction.

Run with workbench.py's private desktop, a fresh profile and files generated
below. All member bytes (even the deliberately mismatched ones) are plain
text or tiny single-color PNGs. No external viewer or shell operation.
"""
from __future__ import annotations

from io import BytesIO, UnsupportedOperation
import secrets
import struct
import time
import zipfile

import win32con as wc
import win32gui
import win32process
import workbench_vault as vault

from host import digest
from preview import absent, close, color_visible, encrypted_fixture, frame, has, open_readonly, png
from preview import refresh, sample as fixture, tile
from preview_grid import DATA, FIRST, geometry, pixels, sample
from workbench import Access, launch, main, require, until
from browser import view


BAD_TEXT = "00-损坏.txt"
GOOD_TEXT = "01-清单.txt"
BAD_IMAGE = "02-错误.png"
GOOD_IMAGE = "03-正常.png"
FORBIDDEN = "THIS-CONTENT-HAS-A-MISMATCHED-CHECKSUM"
EXPECTED = "可正常读取的邻项"
DAMAGED = (214, 48, 165)
VALID = (59, 153, 119)


class Sequential(BytesIO):
    """A normal streaming ZIP writer produces data descriptors."""

    def seek(self, *args):
        raise UnsupportedOperation("sequential output")


def mixed(root, method, descriptor=False):
    path = root / "图文核对.zip"
    payloads = {
        BAD_TEXT: FORBIDDEN.encode(),
        GOOD_TEXT: (EXPECTED + "\n" + "简体中文等宽文本和 ASCII 12345\n" * 3800 + "END-OF-TEXT").encode(),
        BAD_IMAGE: png(540, 180, DAMAGED),
        GOOD_IMAGE: png(320, 160, VALID),
    }
    data = Sequential() if descriptor else BytesIO()
    with zipfile.ZipFile(data, "w") as z:
        for name, body in payloads.items():
            info = zipfile.ZipInfo(name, date_time=(2025, 8, 18, 9, 30, 0))
            z.writestr(info, body, compress_type=method)
    output = bytearray(data.getvalue())
    with zipfile.ZipFile(BytesIO(output)) as reader:
        require(reader.testzip() is None, "Invalid initial ZIP")
        offset = reader.start_dir
        damaged = set() if descriptor else {BAD_TEXT, BAD_IMAGE}
        for entry in reader.infolist():
            require(bool(entry.flag_bits & 8) == descriptor, "Descriptor flag differs")
            require(output[offset:offset+4] == b"PK\x01\x02", "Central record expected")
            if entry.filename in damaged:
                # Only modify the two checksum fields in our in-memory
                # fixture. Keep the actual file bytes and lengths intact.
                for crc in (entry.header_offset + 14, offset + 16):
                    require(struct.unpack_from("<I", output, crc)[0] == entry.CRC, "Expected CRC")
                    output[crc] ^= 1
            offset += 46 + sum(struct.unpack_from("<HHH", output, offset + 28))
    with path.open("xb") as file:
        file.write(output)
    with zipfile.ZipFile(path) as reader:
        for name, expected in payloads.items():
            try:
                contents = reader.read(name)
            except zipfile.BadZipFile as ex:
                require(name in damaged and "CRC" in str(ex), "Unexpected fixture read failure")
            else:
                require(name not in damaged and contents == expected, "Fixture check failed")
    return path


def dark(w):
    w.button("浅色模式", Access.BUTTON)
    w.button("深色模式", Access.BUTTON)
    w.wait_for("跟随系统", Access.BUTTON)


def rejected(w, name, screenshot):
    open_readonly(w, name)
    has(w, "CRC 校验")
    absent(w, "stream decode/checksum failed")
    absent(w, "NanaZip")
    absent(w, FORBIDDEN)
    w.absent("复制文本")
    require(not color_visible(w, DAMAGED), "Bad image was rendered")
    w.shot(screenshot)
    close(w, name)


def verify(exe, root, out, result, method, descriptor):
    source = mixed(root, method, descriptor)
    sha = digest(source)
    with launch(exe, [source], root / "profile", out, result) as w:
        w.wait_for(BAD_TEXT, Access.ENTRY)
        dark(w)
        if not descriptor:
            rejected(w, BAD_TEXT, "00-text-crc")
            rejected(w, BAD_IMAGE, "01-image-crc")
        open_readonly(w, GOOD_TEXT)
        has(w, EXPECTED)
        w.wait_for("复制文本", Access.BUTTON)
        w.shot("02-text")
        x, y = round(744*w.input.scale), round(524*w.input.scale)
        w.input.resize(x, y)
        until(lambda: w.app.info(w.hwnd)["client"][2:] == (x, y), "Unexpected narrow client size")
        w.key(wc.VK_END)
        end = w.wait_for("END-OF-TEXT")
        footer = w.wait_for("复制文本", Access.BUTTON)
        # Merely being present in UIA does not prove that the painted row
        # clears the sticky action bar. Account for its top padding too.
        require(end.rect[3] - end.rect[1] >= 20*w.input.scale and
                footer.rect[1] - end.rect[3] >= 15*w.input.scale,
                "Last text row is covered by the action bar")
        result.update(end_line=end.rect, footer_button=footer.rect)
        w.shot("03-narrow-end")
        close(w, GOOD_TEXT)
        open_readonly(w, GOOD_IMAGE)
        frame(w, 320, 160, VALID, "04-neighbor")
        close(w, GOOD_IMAGE)
        view(w, "大图标")
        if not descriptor:
            has(w, "缩略图不可用")
        tile(w, GOOD_IMAGE, VALID, "05-grid")
        if descriptor:
            tile(w, BAD_IMAGE, DAMAGED, "06-descriptor-valid")
            absent(w, "缩略图不可用")
        else:
            require(not color_visible(w, DAMAGED), "Bad thumbnail remained visible")
            # A cached failure or plaintext must not turn into a success
            # merely because a valid neighboring member was read.
            rejected(w, BAD_TEXT, "06-recheck")
    require(digest(source) == sha, "Reading a damaged archive modified it")
    result.update(original=sha, method=method, descriptor=descriptor, corrupt=0 if descriptor else 2)


def store(exe, root, out, result):
    verify(exe, root, out, result, zipfile.ZIP_STORED, False)


def deflate(exe, root, out, result):
    verify(exe, root, out, result, zipfile.ZIP_DEFLATED, False)


def descriptor(exe, root, out, result):
    verify(exe, root, out, result, zipfile.ZIP_DEFLATED, True)


def visible(w):
    # Only fully visible tiles. Ignore the first row when it is clipped
    # by the fixed title and toolbar during a partial vertical scroll.
    return {key: xy for key, xy in geometry(w).items() if xy[1] > 190*w.input.scale}


def viewport(w):
    latest = {}

    def complete():
        points = visible(w)
        if len(points) < 8:
            return False
        bitmap = w.app.capture(w.hwnd)
        if pixels(bitmap, points) == len(points) and points == visible(w):
            latest.update(points)
            return True
        return False

    until(complete, "Incomplete visible images", 12)
    return set(latest)


def eviction(exe, root, out, result):
    source = sample(root, "deflate")
    original = digest(source)
    seen, pages = set(), []
    with launch(exe, [source], root / "profile", out, result) as w:
        w.wait_for(FIRST, Access.ENTRY)
        dark(w)
        view(w, "大图标")
        for index in range(14):
            if index:
                w.wheel(4)
            page = viewport(w)
            seen.update(page)
            pages.append(sorted(page))
            if not index or len(seen) > 96:
                w.shot(f"{index:02d}-visible")
            if len(seen) > 96:
                break
        require(len(seen) > 96, f"Only {len(seen)} different image colors were checked")
        w.button(min(page), Access.ENTRY)
        w.key(wc.VK_HOME)
        until(lambda: FIRST in visible(w), "Home did not reveal the first tile")
        require(FIRST in viewport(w), "The first tile was not repainted")
        w.shot("14-return")
        # Do not assume eviction order. The user-visible contract is that
        # the first page remains correct after the retention limit is crossed.
    require(digest(source) == original, "Scrolling changed input bytes")
    result.update(original=original, visible_pages=pages, verified_unique=len(seen), total=len(DATA))


def restore_changed(exe, root, out, result):
    """Reopen the same modal after the owned ordinary input was edited while minimized."""
    label, old, new = "note.txt", "was-open-before-minimize", "changed-during-minimize"
    source = fixture(root, "恢复窗口.zip", {label: old.encode()})
    replacement = fixture(root, "普通样本.zip", {label: new.encode()})
    before, after = digest(source), digest(replacement)
    with launch(exe, [source], root / "profile", out, result) as w:
        open_readonly(w, label)
        has(w, old)
        w.shot("00-visible")
        w.app.check(w.hwnd)
        win32gui.PostMessage(w.hwnd, wc.WM_SYSCOMMAND, wc.SC_MINIMIZE, 0)
        until(lambda: win32gui.IsIconic(w.hwnd), "View did not minimize")
        time.sleep(.25)
        require(source.resolve() == root.resolve() / "恢复窗口.zip" and digest(source) == before,
                "Unexpected source")
        with source.open("r+b") as output:
            output.write(replacement.read_bytes())
            output.truncate()
        require(digest(source) == after, "Fixture remained unchanged")
        require(w.app.alive() and win32gui.IsIconic(w.hwnd) and
                win32process.GetWindowThreadProcessId(w.hwnd)[1] == w.app.pid,
                "Minimized window owner changed")
        win32gui.PostMessage(w.hwnd, wc.WM_SYSCOMMAND, wc.SC_RESTORE, 0)
        until(lambda: not win32gui.IsIconic(w.hwnd), "View did not restore")
        has(w, "压缩包已变化或无法确认版本")
        absent(w, old)
        absent(w, new)
        w.absent("复制文本")
        w.shot("01-expired")
        close(w, label)
        refresh(w)
        w.shot("02-reloaded", .5)
        w.wait_for(label, Access.ENTRY)
        open_readonly(w, label)
        has(w, new)
        absent(w, old)
        w.shot("03-current")
    require(digest(source) == after, "Rechecking modified input bytes")
    result.update(previous=before, updated=after, rejected=True)


def vault_refill(exe, root, out, result):
    """Clear previously decoded text on explicit vault fill, even for the same key."""
    known = secrets.token_hex(14)
    profile = root / "profile"
    member, source, marker = encrypted_fixture(exe, root, known)
    original = digest(source)
    with vault.launch(exe, [source], profile, out, result) as w:
        open_readonly(w, member.name)
        absent(w, marker)
        w.shot("00-prompt")
        vault.type_known(w, "密码", known)
        w.submit()
        has(w, marker)
        w.wait_for("复制文本", Access.BUTTON)
        # The book is brand new under the checked disposable profile.
        # No captures while a populated password field is visible.
        w.button("从密码本选择")
        w.wait_for(vault.EMPTY)
        vault.add(w, known)
        stored = vault.database(profile).read_bytes()
        w.shot("01-explicit-choice")
        w.button(vault.NOTE, Access.ENTRY)
        w.button("使用所选密码")
        w.absent("使用所选密码")
        w.wait_for("使用密码预览", Access.BUTTON)
        absent(w, marker)
        w.absent("复制文本")
        require(all(known not in entry.name for entry in w.ax.snapshot()),
                "Filled credential in UIA")
        w.button("使用密码预览", Access.BUTTON)
        has(w, marker)
        w.wait_for("复制文本", Access.BUTTON)
        close(w, member.name)
        w.shot("02-closed")
    vault.checked(profile, known, True)
    require(vault.database(profile).read_bytes() == stored, "Selection modified the book")
    require(digest(source) == original and member.read_bytes() == marker.encode(),
            "Preview changed its source")
    result.update(original=original, filled=True, cleared=True, explicit_retry=True)


if __name__ == "__main__":
    cases = (store, deflate, descriptor, eviction, restore_changed)
    raise SystemExit(main({**{fn.__name__: fn for fn in cases},
                           "vault_refill": vault.protected(vault_refill)}))
