"""Check that equal-size text entries with one member path stay bound to the correct tab."""
from __future__ import annotations

from codecs import BOM_UTF16_BE, BOM_UTF8
from zipfile import ZipFile, ZipInfo

from host import digest
from preview import close, controls, open_readonly
from workbench import Access, launch, main, require

ENTRY = "正文.txt"
TEXTS = [
    ("旧资料", "第一份来自广东", "gbk", b""),
    ("年报", "第二份年度报告", "utf-16-be", BOM_UTF16_BE),
    ("书稿", "第三份最终书稿", "utf-8", BOM_UTF8),
]


def tabs(exe, root, out, result):
    sources = []
    for title, line, codec, bom in TEXTS:
        path = root / f"{title}.zip"
        data = bom + (line + "\r\n").encode(codec)
        space = " ".encode(codec)
        padding, remainder = divmod(192 - len(data), len(space))
        require(padding > 0 and not remainder, "Bad text sample")
        with ZipFile(path, "x") as z:
            z.writestr(ZipInfo(ENTRY), data + space * padding)
            z.writestr(ZipInfo(title + ".md"), b"Marker")
        with ZipFile(path) as z:
            require(z.testzip() is None and z.getinfo(ENTRY).file_size == 192, "Bad test ZIP")
        sources.append(path)
    result["originals"] = {p.name: digest(p) for p in sources}
    result["opened"] = []
    with launch(exe, sources, root / "profile", out, result) as w:
        for path in sources:
            w.wait_for(path.name, Access.TAB)
        for index, n in enumerate((0, 1, 2, 1, 0, 2), 1):
            title, line, codec, _ = TEXTS[n]
            w.button(sources[n].name, Access.TAB)
            w.wait_for(title + ".md", Access.ENTRY)
            require(not set(row[1] for row in TEXTS).intersection(controls(w)), "Old body after close")
            open_readonly(w, ENTRY)
            w.wait_for(line)
            w.wait_for("复制文本", Access.BUTTON)
            w.shot(f"{index:02}-{codec}")
            visible = set(row[1] for row in TEXTS).intersection(controls(w))
            require(visible == {line}, f"Body does not belong to {title}")
            result["opened"].append(title)
            close(w, ENTRY)
            w.wait_for(title + ".md", Access.ENTRY)
    require(result["originals"] == {p.name: digest(p) for p in sources}, "Changed source ZIP")


if __name__ == "__main__":
    raise SystemExit(main({"tabs": tabs}))
