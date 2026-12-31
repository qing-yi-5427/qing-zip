"""Check preview content and thumbnail visibility across nested modals.

Only generated ordinary ZIPs in a private profile. No clipboard, external image
viewer, file manager shell action or special filesystem operations are used.
"""
from __future__ import annotations

import win32con as wc
import win32gui

from browser import view
from host import digest
from preview import absent, has, open_readonly, png, refresh, sample, tile
from workbench import Access, launch, main, require, until

OLD, NEW = (248, 17, 45), (30, 211, 99)


def replace_fresh(root, filename, source, before, replacement):
    require(source.resolve() == root.resolve()/filename and digest(source) == before,
            "Unexpected source to update")
    with source.open("r+b") as output:
        output.write(replacement.read_bytes())
        output.truncate()
    require(digest(source) == digest(replacement), "Fixture remained unchanged")


def center(w, label):
    left, top, right, bottom = w.wait_for(label, Access.ENTRY).rect
    outer = win32gui.GetWindowRect(w.hwnd)
    origin = win32gui.ClientToScreen(w.hwnd, (0, 0))
    return (round((left+right)*.5 + origin[0] - outer[0]),
            round(top + (bottom-top)*.39 + origin[1] - outer[1]))


def pixel(w, point):
    return list(w.app.capture(w.hwnd).getpixel(point)[:3])


def guarded_grid(exe, root, out, result):
    filename, note = "图库.zip", "00-note.txt"
    old, new = "preview-before-edit", "updated-by-fixture"

    def files(text, color):
        image = png(184, 184, color)
        return {note: text.encode(), **{f"image-{n:02d}.png": image for n in range(40)}}

    source = sample(root, filename, files(old, OLD))
    replacement = sample(root, "更新样本.zip", files(new, NEW))
    before, after = digest(source), digest(replacement)
    with launch(exe, [source], root/"profile", out, result) as w:
        w.wait_for(note, Access.ENTRY)
        view(w, "大图标")
        w.wait_for("缩小图标", Access.BUTTON)
        tiles = [item for item in w.ax.snapshot()
                 if item.role == Access.ENTRY and item.name.endswith(".png")]
        visible = min(tiles, key=lambda item: (item.rect[1], -item.rect[0]))
        point = center(w, visible.name)
        _, _, width, _ = w.app.info(w.hwnd)["client"]
        require(point[0] > width * .5 + 390 * w.input.scale, "No tile outside the sheet")
        tile(w, visible.name, OLD, "01-before")
        result.update(point=point, name=visible.name, before=pixel(w, point))
        open_readonly(w, note)
        has(w, old)
        w.button("解压此项", Access.BUTTON)
        w.wait_for("解压当前文件")
        w.shot("02-child")
        replace_fresh(root, filename, source, before, replacement)
        w.key(wc.VK_ESCAPE)
        has(w, "压缩包已变化或无法确认版本")
        absent(w, old)
        absent(w, new)
        w.absent("复制文本")
        w.shot("03-expired")
        color = result["expired"] = pixel(w, point)
        require(max(color) - min(color) < 80,
                f"Stale image painted behind rejected preview at {point}: {color}")
        w.key(wc.VK_ESCAPE)
        w.wait_for(note, Access.ENTRY)
        has(w, "缩略图不可用")
        w.shot("04-review")
        refresh(w)
        w.wait_for(note, Access.ENTRY)
        tile(w, visible.name, NEW, "05-current")
        open_readonly(w, note)
        has(w, new)
        absent(w, old)
        w.shot("06-current-text")
    require(digest(source) == after and digest(replacement) == after, "Archive bytes changed")
    result.update(original=before, replacement=after)


def long_folder(exe, root, out, result):
    folder = "资料" + "归档中的目录名称较长" * 18
    note = folder + "/note.txt"
    raw = "\n".join([f"record-{i:04d}" for i in range(450)] + ["end-of-preview"])
    source = sample(root, "说明.zip", {note: raw.encode()})
    original = digest(source)
    with launch(exe, [source], root/"profile", out, result) as w:
        w.button(folder+"/", Access.ENTRY)
        w.submit()
        w.wait_for(note, Access.ENTRY)
        width, height = round(744*w.input.scale), round(524*w.input.scale)
        w.input.resize(width, height)
        until(lambda: w.app.info(w.hwnd)["client"][2:] == (width, height),
              "Unexpected narrow client size")
        open_readonly(w, note)
        w.wait_for("复制文本", Access.BUTTON)
        w.shot("01-first")
        w.key(wc.VK_END)
        end = w.wait_for("end-of-preview")
        footer = w.wait_for("复制文本", Access.BUTTON)
        result.update(end_line=end.rect, footer=footer.rect)
        w.shot("02-last")
        require(end.rect[3] - end.rect[1] >= 20*w.input.scale and
                footer.rect[1] - end.rect[3] >= 15*w.input.scale,
                "Folder label pushed the last text row behind the action bar")
        require(any(folder in i.name for i in w.ax.snapshot()), "Full parent missing in UIA")
        w.key(wc.VK_HOME)
        has(w, "record-0000")
    require(digest(source) == original, "Preview changed source")
    result["original"] = original


def popup_scope(exe, root, out, result):
    """Visible rows behind a popup are not children of the active UIA menu."""
    note, marker = "note.txt", "private-fixture-line"
    source = sample(root, "菜单.zip", {note: marker.encode(), "missing.png": b"not a png"})
    original = digest(source)
    with launch(exe, [source], root/"profile", out, result) as w:
        open_readonly(w, note)
        has(w, marker)
        w.wait_for("复制文本", Access.BUTTON)
        w.button("文本编码 自动识别")
        w.wait_for("UTF-8", Access.MENU)
        w.shot("01-codecs")
        result["text_behind_menu"] = [i.name for i in w.ax.snapshot() if marker in i.name]
        w.key(wc.VK_ESCAPE)
        w.absent("UTF-8")
        has(w, marker)
        w.key(wc.VK_ESCAPE)
        w.wait_for(note, Access.ENTRY)
        view(w, "大图标")
        has(w, "缩略图不可用")
        w.button("列表和视图设置", Access.BUTTON)
        w.wait_for("详细信息", Access.MENU)
        w.shot("02-gallery")
        result["badges_behind_menu"] = [i.name for i in w.ax.snapshot() if "缩略图不可用" in i.name]
        w.key(wc.VK_ESCAPE)
        w.absent("详细信息")
        has(w, "缩略图不可用")
        w.shot("03-back")
    require(digest(source) == original, "Popup navigation changed source")
    result["original"] = original
    require(not result["text_behind_menu"] and not result["badges_behind_menu"],
            "Background labels entered the active menu's accessibility tree")


if __name__ == "__main__":
    raise SystemExit(main({f.__name__: f for f in (guarded_grid, long_folder, popup_scope)}))
