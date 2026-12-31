"""Generate the representative guide screenshots from the actual packaged UI.

Use only the release's own redistributable files and a synthetic ordinary ZIP.
No settings, names, documents or screen pixels from a personal profile are used.
"""
from functools import partial
from hashlib import sha256
from io import BytesIO
import zipfile

import win32con as wc

from browser import view
from creation_controls import seed
from workbench import Access, launch, main, require, same_archive


def zip_bytes(files):
    stream = BytesIO()
    with zipfile.ZipFile(stream, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for i, (name, data) in enumerate(files.items()):
            info = zipfile.ZipInfo(name, (2026, 12, 18, 10 + i // 12, i % 12 * 5, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(info, data)
    return stream.getvalue()


def kit(folder):
    logo = (folder / "assets/qing-zip.png").read_bytes()
    icons = {p.name: p.read_bytes() for p in sorted((folder / "assets/icons").glob("*.ico"))}
    require(len(icons) == 5 and logo.startswith(b"\x89PNG\r\n\x1a\n"), "Incomplete packaged artwork")
    data = {
        "01  品牌标识/qing-zip.png": logo,
        **{"02  格式图标/" + key: value for key, value in icons.items()},
        "03  使用手册/深度解压.md": (folder / "docs/deep-extraction.md").read_bytes(),
        "03  使用手册/文件恢复.md": (folder / "docs/archive-recovery.md").read_bytes(),
        "04  开发资料/构建与验证.md": (folder / "CONTRIBUTING.md").read_bytes(),
        "05  许可声明/第三方组件.txt": (folder / "licenses/THIRD-PARTY-NOTICES.txt").read_bytes(),
        "qing-zip.png": logo,
        "图标合集.zip": zip_bytes(icons),
        "快速入门.md": (folder / "README.md").read_bytes(),
        "使用许可.txt": (folder / "LICENSE").read_bytes(),
        "问题反馈.md": (folder / "SECURITY.md").read_bytes(),
    }
    data["文件清单.csv"] = ("文件,字节\r\n" + "".join(
        f"{name},{len(value)}\r\n" for name, value in data.items())).encode("utf-8-sig")
    return data


def inspect(exe, root, out, result, *, theme):
    profile = root / "profile"
    seed(profile, theme=theme, iconSize=106)
    content = kit(exe.parent)
    source = root / "青栀设计 · 交付资料.zip"
    payload = zip_bytes(content)
    source.write_bytes(payload)
    selected = "快速入门.md"
    with launch(exe, [source], profile, out, result) as w:
        for name in ("图标合集.zip", selected, "qing-zip.png", "文件清单.csv"):
            w.wait_for(name, Access.ENTRY)
        w.shot("01-workbench", .36)
        w.button(selected, Access.ENTRY)
        w.wait_for("解压选中", Access.BUTTON)
        w.shot("02-selection", .36)
        w.key(wc.VK_SPACE)
        w.wait_for("复制文本")
        w.shot("03-preview", .42)
        w.key(wc.VK_ESCAPE)
        w.wait_for(selected, Access.ENTRY)
        view(w, "大图标")
        w.wait_for("qing-zip.png", Access.ENTRY)
        w.shot("04-icons", .36)
        view(w, "详细信息")
        w.wait_for("解压选中", Access.BUTTON)
        w.button("解压选中", Access.BUTTON)
        w.wait_for("保存到", Access.EDIT)
        w.key(wc.VK_ESCAPE)
        w.wait_for(selected, Access.ENTRY)
    require(source.read_bytes() == payload, "Guide operations changed the source")
    same_archive(source, content)
    require(not (root / selected).exists() and not (root / source.stem).exists(),
            "Cancelled guide operation produced output")
    result.update(theme=theme, entries=len(content), sha256=sha256(payload).hexdigest(),
                  original_retained=True, cancelled=True)


if __name__ == "__main__":
    raise SystemExit(main({name: partial(inspect, theme=name) for name in ("light", "dark")}))
