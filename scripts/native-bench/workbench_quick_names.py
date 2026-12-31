"""Ordinary legacy ZIP names in separate quick requests and a mixed nested archive."""
from functools import partial
from io import BytesIO
import struct
import zipfile
import zlib

from host import private_app
from workbench import Access, Window, main, require, until
from workbench_quick_handoff import KEEP, proof

CASES = [
    ("gbk", "工作计划和报表.txt"),
    ("cp932", "日本語の資料と写真.txt"),
    ("big5", "繁體中文資料與檔案.txt"),
    ("cp949", "한글 문서 보고서.txt"),
    ("cp866", "отчёт о работе.txt"),
    ("utf8", "✨计划と설명.txt"),
]


def member(enc, name, hint, children=()):
    raw = name.encode(enc)
    placeholder = ("n" if children else "x") * len(raw)
    item = zipfile.ZipInfo(placeholder)
    if hint:
        path = struct.pack("<BI", 1, zlib.crc32(raw)) + name.encode("utf8")
        item.extra = struct.pack("<HH", 0x7075, len(path)) + path
    buf = BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr(item, enc.encode("ascii"))
        for child, data in children:
            z.writestr(child, data)
    # Replace only the name in matching local and central headers. Keep bit 11 clear.
    data = buf.getvalue()
    marker = placeholder.encode("ascii")
    require(data.count(marker) == 2, "Unexpected ZIP fixture")
    return data.replace(marker, raw)


def exercise(exe, root, out, result, *, nested=False, hint=False, ordinary=False):
    folder = root / "archives"
    folder.mkdir()
    expected = dict(CASES)
    sources = []
    if nested:
        # The parent has its own non-Unicode GBK name. Each child must
        # resolve its own names even if the outer page was confidently detected.
        outer = folder / "outer.zip"
        children = [(enc + ".zip", member(enc, name, hint)) for enc, name in CASES[1:]]
        outer.write_bytes(member("gbk", expected["gbk"], False, children))
        sources.append(outer)
    else:
        for enc, name in CASES:
            path = folder / (enc + ".zip")
            path.write_bytes(member(enc, name, hint))
            sources.append(path)
    before = [proof(p) for p in sources]
    record = {}
    result["runs"] = [record]
    verb = "--smart-extract" if ordinary else KEEP
    with private_app(exe, [verb, *sources], root / "profile", record) as app:
        w = Window(app, out, record)
        until(lambda: len(list(folder.rglob("*.txt"))) == len(expected),
              "Waiting for extracted files", timeout=25)
        w.wait_for("查看结果", Access.BUTTON)
        w.shot("result")
    require(before == [proof(p) for p in sources], "Changed originals")
    files = [p for p in folder.rglob("*") if p.is_file() and p not in sources]
    observed = {p.read_bytes().decode("ascii"): p.name for p in files}
    result.update(observed=observed, originals_intact=True, verb=verb)
    require(len(files) == len(expected) and observed == expected, f"Wrong outputs {observed}")


def override(exe, root, out, result):
    from browser import only
    from creation_controls import seed
    from workbench import launch
    from workbench_encoding_review import candidate
    from workbench_encodings import open_settings, sample

    source = root / "manual.zip"
    names, markers, _ = sample(source, "cp949", "문서", 1)
    before = proof(source)
    other = names[0].encode("cp949").decode("gbk")
    require(names[0] != other, "Not an ambiguous sample")
    profile = root / "profile"
    seed(profile, sameFolder=True, overwrite="error", reduceMotion=True,
         deepExtract=False, openAfter=False, closeAfter=False)
    with launch(exe, [source], profile, out, result) as w:
        only(w, *names)
        open_settings(w)
        candidate(w, 936, other)
        w.button("应用", Access.BUTTON)
        only(w, other)
        w.button("解压方式", Access.BUTTON)
        w.button("整包深度解压…", Access.MENU)
        w.wait_for("调整深度解压限制", Access.BUTTON)
        w.button("解压", Access.BUTTON)
        until(lambda: any(i.name.startswith("深度解压  ·  manual.zip") and i.name.endswith("已完成")
                          for i in w.ax.snapshot()), "Pending manual extraction", timeout=25)
        w.shot("manual")
    output = root / source.stem
    files = [p for p in output.rglob("*") if p.is_file()]
    require(len(files) == 1 and files[0].name == other
            and files[0].read_bytes() == markers[0].encode("ascii"), "Ignored the selected code page")
    require(proof(source) == before, "Input changed")
    result.update(auto=names[0], manual=other, originals_intact=True)


if __name__ == "__main__":
    raise SystemExit(main({
        "override": override,
        "ordinary": partial(exercise, ordinary=True),
        "unicode_path": partial(exercise, hint=True),
        "legacy": exercise,
        "nested": partial(exercise, nested=True),
    }))
