"""Review legacy and UTF-8 ZIP names on the private Windows desktop.

Use generated, regular ZIPs of inert text only. No extraction, archive edit,
password operation, clipboard interaction or shell integration.
"""
from __future__ import annotations

import hashlib
import time
import zipfile

import win32con as wc

from browser import entries, only
from workbench import Access, archive, launch, main, require, until


CASES = {
    "utf8": ("utf-8", "UTF-8", "简报"),
    "gbk": ("gbk", "简体中文 GBK", "目录"),
    "big5": ("cp950", "繁体中文 Big5", "測試"),
    "korean": ("cp949", "韩文", "문서"),
    "japanese": ("cp932", "日文 Shift-JIS", "日本語"),
    "oem": ("cp437", "OEM US", "Café"),
    "cyrillic": ("cp866", "俄文 OEM", "Москва"),
    "wide": ("utf-8", "UTF-8", "青栀项目制作文件" * 8),
    "edge": ("utf-8", "UTF-8", "青栀项目制作" * 5 + "交付"),
}


def sample(path, codec, stem, count):
    names = [f"{i:02d}-{stem}.txt" for i in range(1, count + 1)]
    markers = [f"plain member {codec}-{i:02d}" for i in range(1, count + 1)]
    raw = [name.encode(codec) for name in names]
    require(all(r.decode(codec) == name and b"/" not in r and b"\\" not in r
                for r, name in zip(raw, names)), "Not a flat reversible fixture")
    placeholders = [f"{i:02d}-{'x' * len(stem.encode(codec))}.txt" for i in range(1, count + 1)]
    data = archive({p: m.encode("ascii") for p, m in zip(placeholders, markers)})
    for placeholder, actual in zip(placeholders, raw):
        name = placeholder.encode("ascii")
        require(data.count(name) == 2 and len(name) == len(actual), "Unexpected ZIP fixture")
        data = data.replace(name, actual)
    with path.open("xb") as output:
        output.write(data)
    with zipfile.ZipFile(path) as z:
        require(all(not m.flag_bits & 0x800 for m in z.infolist()), "Fixture has a UTF-8 flag")
        require([m.filename.encode("cp437") for m in z.infolist()] == raw, "Raw names differ")
        require(z.testzip() is None, "Invalid ZIP fixture")
    return names, markers, hashlib.sha256(data).hexdigest()


def open_settings(w):
    # A refreshed listing can precede the resized toolbar's UIA bounds,
    # especially after changing code pages on a narrow display.
    def stable_menu():
        before = w.ax.point("压缩包更多操作", Access.BUTTON)
        time.sleep(max(.25, w.functional_delay))
        return before == w.ax.point("压缩包更多操作", Access.BUTTON)

    until(stable_menu, "Unstable archive toolbar")
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("文件名编码…", Access.MENU)
    w.wait_for("条目 1", Access.ENTRY)


def name_case(kind):
    codec, label, stem = CASES[kind]

    def test(exe, root, out, result):
        path = root/(kind + ".zip")
        names, markers, original = sample(path, codec, stem, 10 if kind == "gbk" else 1)
        with launch(exe, [path], root/"profile", out, result) as w:
            until(lambda: len(entries(w)) == len(names), "Archive listing did not settle")
            if kind in ("wide", "edge"):
                scale = w.input.scale
                w.input.resize(round(780 * scale), round(525 * scale))
            open_settings(w)
            w.button("仅当前压缩包 自动识别")
            w.button(label, Access.MENU)
            w.wait_for("条目 1", Access.ENTRY)
            w.wait_for(names[0], 50020)
            w.shot("01-names")
            visible = {i.name for i in w.ax.snapshot() if i.role == 50020 and i.name in names}
            if kind in ("wide", "edge"):
                w.button("条目 1", Access.ENTRY)
                w.wait_for("条目 1\n" + names[0], 50020)
                w.shot("02-expanded")
            if len(names) > 8:
                w.button("条目 1", Access.ENTRY)
                w.key(wc.VK_END)
                w.wait_for("条目 8", Access.ENTRY)
                w.wait_for(names[7], 50020)
                visible.update(i.name for i in w.ax.snapshot() if i.role == 50020 and i.name in names)
                require("条目 9" not in dict(entries(w)), "More than eight previews")
                w.shot("02-last")
            require(visible == set(names[:8]), f"Unexpected preview names: {visible}")
            result.update(preview_names=sorted(visible))
            w.button("应用", Access.BUTTON)
            only(w, *names)
            w.shot("03-applied")
            w.button(names[-1], Access.ENTRY)
            w.key(wc.VK_SPACE)
            w.wait_for(markers[-1], 50020)
            w.wait_for("复制文本", Access.BUTTON)
            w.shot("04-preview")
            w.key(wc.VK_ESCAPE)
            only(w, *names)
            open_settings(w)
            w.wait_for("仅当前压缩包 " + label)
            w.wait_for(names[0], 50020)
            w.button("取消", Access.BUTTON)
            only(w, *names)
        require(hashlib.sha256(path.read_bytes()).hexdigest() == original, "Source ZIP changed")
        result.update(codec=codec, original=original, last_member=names[-1])

    return test


if __name__ == "__main__":
    raise SystemExit(main({name: name_case(name) for name in CASES}))
