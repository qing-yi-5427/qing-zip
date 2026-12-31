"""M03. Refuse editing numbered ZIP members and a complete ordinary 7z set.

Use one disposable listing and private desktop per case. No edit submission,
deletion confirmation, extraction or application outside the isolated package.
"""
from io import BytesIO
import random
import warnings
import zipfile

import win32con as wc

from browser import only
from creation_controls import seed
from workbench import Access, ROOT, launch, main, require, until
from workbench_deep_identity import private
from workbench_list_focus import inspect_selection
from workbench_maintenance_more import fresh
from workbench_many_results import put, stamps
from workbench_properties_sessions import build_7z


NUMBERED = "归档含重名条目，不能直接修改。请先编号解压并核对文件。"
SPLIT = "分卷压缩包不能直接修改。请先完整解压，再重新打包。"
KEYS = (("rename", wc.VK_F2), ("delete", wc.VK_DELETE), ("add", wc.VK_INSERT))


def workspace(exe, root):
    profile = fresh(root)
    require(exe.is_relative_to(ROOT) and exe.name == "qing-zip.exe"
            and b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Expected a local native test build")
    seed(profile, reduceMotion=True, openAfter=False, closeAfter=False)
    folder = root / "inputs"
    folder.mkdir()
    return profile, folder


def refusal(w, expected, message, intact, result):
    only(w, *expected)
    selected = next(name for name, active in expected.items() if active)
    w.button(selected, Access.ENTRY)

    def check_selection():
        only(w, *expected)
        until(lambda: inspect_selection(w, expected) == expected,
              "The read-only selection was lost or moved")
        w.wait_for("选中项的更多操作", Access.BUTTON)
        controls = {item.name for item in w.ax.snapshot()}
        forbidden = {"重命名", "删除", "包内完整名称", "保存名称", "删除包内条目",
                     "确认删除", "更新方式 添加并替换同名文件", "关闭对话框"}
        require(not controls.intersection(forbidden), "An editing control became available")

    check_selection()
    w.shot("01-selection")
    result["refusals"] = []
    for index, (action, vk) in enumerate(KEYS, 2):
        # A toast can last 4.5 seconds. Require an absent -> present transition
        # on each key so that a previous refusal can never satisfy a later one.
        w.absent(message)
        check_selection()
        w.key(vk)
        w.wait_for(message, Access.STATUS)
        check_selection()
        w.shot(f"{index:02}-{action}")
        intact()
        result["refusals"].append(dict(action=action, vk=vk, message=message))

    w.button("选中项的更多操作", Access.BUTTON)
    w.wait_for("属性", Access.MENU)
    w.absent("重命名…")
    w.absent("删除…")
    w.shot("05-menu")
    w.key(wc.VK_ESCAPE)
    check_selection()


def inspect(exe, root, out, result, profile, source, files, names, message):
    folder = source.parent
    frozen = stamps(files)
    layout = {folder, profile}
    if message == SPLIT:
        layout.add(root / "builder")

    def intact():
        require(set(root.iterdir()) == layout and set(folder.iterdir()) == set(files),
                "An output appeared or a source disappeared")
        require(stamps(files) == frozen and all(p.read_bytes() == data for p, data in files.items()),
                "Input identity, modification time or bytes changed")

    intact()
    with launch(exe, [source], profile, out, result) as w:
        private(w, exe, profile)
        if message == NUMBERED:
            w.wait_for("已为 2 个重名条目编号。此归档只读。")
            w.wait_for("编号解压", Access.BUTTON)
        refusal(w, names, message, intact, result)
    intact()
    result.update(originals=frozen, unchanged=True, members=list(names), menu_guarded=True)


def numbered(exe, root, out, result):
    profile, folder = workspace(exe, root)
    path = folder / "catalog.zip"
    payloads = [b"first entry\n", b"other entry with the same name\n"]
    stream = BytesIO()
    with warnings.catch_warnings(), zipfile.ZipFile(stream, "w", zipfile.ZIP_DEFLATED) as z:
        warnings.filterwarnings("ignore", r"Duplicate name", UserWarning)
        for payload in payloads:
            z.writestr("card.txt", payload)
    original = stream.getvalue()
    put(path, original)
    names = {"card (1).txt": False, "card (2).txt": True}
    inspect(exe, root, out, result, profile, path, {path: original}, names, NUMBERED)
    # Reading by name would silently check only the final duplicate.
    with zipfile.ZipFile(path) as z:
        require(z.namelist() == ["card.txt", "card.txt"]
                and [z.read(info) for info in z.infolist()] == payloads,
                "A numbered member changed or disappeared")


def split(exe, root, out, result):
    profile, folder = workspace(exe, root)
    # Use the same private, unencrypted three-part fixture as solid_split.
    helper = exe.with_name("qzip.exe")
    require(helper.resolve(strict=True) == helper and helper.is_file(),
            "Expected the packaged fixture builder next to the native binary")
    sources = {folder / name: random.Random(750 + i).randbytes(20_000 + i)
               for i, name in enumerate(("alpha.bin", "beta.bin"))}
    for path, data in sources.items():
        put(path, data)
    before = stamps(sources)
    block = 16 * 1024
    build_7z(exe, folder, root / "builder", folder / "paired.7z", list(sources), part=block)
    parts = [folder / f"paired.7z.{i:03d}" for i in range(1, 4)]
    require(set(folder.iterdir()) == {*sources, *parts} and stamps(sources) == before,
            "Expected only the two inputs and three contiguous volumes")
    volumes = {p: p.read_bytes() for p in parts}
    require([len(volumes[p]) for p in parts[:2]] == [block, block]
            and 0 < len(volumes[parts[-1]]) <= block
            and volumes[parts[0]].startswith(b"7z\xbc\xaf\x27\x1c"),
            "Invalid 7z volume lengths or signature")
    names = {"alpha.bin": True, "beta.bin": False}
    inspect(exe, root, out, result, profile, parts[0], sources | volumes, names, SPLIT)
    result.update(part_sizes=[len(volumes[p]) for p in parts])


if __name__ == "__main__":
    raise SystemExit(main({"numbered": numbered, "split": split}))
