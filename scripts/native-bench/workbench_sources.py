"""Verify source selection, undo, virtual parents and positional aliases in GPUI."""
from __future__ import annotations

import zipfile
import win32con as wc

from creation_controls import add_path, begin, choose, click, complete
from creation_reader import hashed
from workbench import Access, TEXT, archive, launch, main, require


def strict_zip(path, expected):
    with zipfile.ZipFile(path) as container:
        require(container.testzip() is None, "Bad member checksum")
        files = [item for item in container.infolist() if not item.is_dir()]
        require(len(files) == len(expected), f"Unexpected member count: {len(files)}")
        require({item.filename: container.read(item) for item in files} == expected,
                f"Wrong source mapping: {[i.filename for i in files]}")
        for item in container.infolist():
            if item.is_dir():
                require(any(name.startswith(item.filename) for name in expected), "Extraneous directory")
    return {k: hashed(v) for k, v in expected.items()}


def multiple(exe, root, out, result):
    inputs = {root / f"part-{i:03}.txt": i.to_bytes(2, "little") + TEXT for i in range(121)}
    for path, content in inputs.items():
        path.write_bytes(content)
    with launch(exe, ["--compress-files", *inputs], root/"profile", out, result) as w:
        w.wait_for("共 121 项")
        w.button("选择 part-000.txt")
        w.button("选择 part-002.txt")
        w.wait_for("已选 2 / 121 项")
        w.shot("01-multiple")
        w.button("移除所选")
        w.wait_for("共 119 项")
        w.absent("文件  part-000.txt")
        w.button("撤销移除")
        w.wait_for("共 121 项")
        w.button("清空")
        w.wait_for("共 0 项")
        w.button("撤销移除")
        w.wait_for("共 121 项")
        w.key(wc.VK_END)
        w.wait_for("文件  part-120.txt", Access.ENTRY)
        w.shot("02-last")
        w.key(wc.VK_DELETE)
        w.wait_for("共 120 项")
        w.key(wc.VK_HOME)
        w.wait_for("文件  part-000.txt", Access.ENTRY)
        w.button("选择 part-001.txt")
        w.wait_for("已选 2 / 120 项")
        w.key(wc.VK_DELETE)
        w.wait_for("共 118 项")
        w.shot("03-retained")
        complete(w)
        w.shot("04-created")
    require(all(p.read_bytes() == content for p, content in inputs.items()), "Removal changed a file")
    selected = {path.name: data for i, (path, data) in enumerate(inputs.items()) if 2 <= i < 120}
    hashes = strict_zip(root/(root.name+".zip"), selected)
    result.update(inputs=len(inputs), verified=len(hashes), original_files_unchanged=True)


def parents(exe, root, out, result):
    a = root/"甲"/"记录.txt"
    b = root/"乙"/"记录.txt"
    nested = root/"附录.zip"
    folder = root/"图纸"
    originals = {a: b"a" + TEXT, b: b"b" + TEXT, nested: archive({"说明.txt": TEXT}),
                 folder/"index.bin": b"\x00\xff"}
    for path, payload in originals.items():
        path.parent.mkdir(exist_ok=True)
        path.write_bytes(payload)
    with launch(exe, ["--compress-files", a, b, nested, folder], root/"profile", out, result) as w:
        w.wait_for("2 个来源的包内路径冲突")
        w.wait_for("原样放入")
        w.shot("01-conflicts")
        w.button("开始压缩")
        w.wait_for("有 2 个来源的包内路径冲突。请修改包内名称或选择分别压缩。")
        require(not (a.parent/"甲.zip").exists(), "Output after rejected draft")
        w.button("保留上一级")
        w.wait_for("文件  甲/记录.txt", Access.ENTRY)
        w.wait_for("文件  乙/记录.txt", Access.ENTRY)
        w.shot("02-parents")
        w.button("选择 甲/记录.txt")
        w.key(wc.VK_DELETE)
        w.wait_for("共 3 项")
        w.button("撤销移除")
        w.wait_for("文件  甲/记录.txt", Access.ENTRY)
        w.button("还原名称")
        w.wait_for("2 个来源的包内路径冲突")
        w.button("保留上一级")
        click(w, "每个来源单独压缩")
        w.absent("已调整 2 个包内名称")
        click(w, "每个来源单独压缩")
        w.wait_for("已调整 2 个包内名称")
        complete(w)
        w.shot("03-created")
    require(all(p.read_bytes() == data for p, data in originals.items()), "Original changed")
    result["members"] = strict_zip(a.parent/"甲.zip", {
        "甲/记录.txt": originals[a], "乙/记录.txt": originals[b], nested.name: originals[nested],
        "图纸/index.bin": b"\x00\xff"})


def alias(w, name, value):
    w.button("文件  " + name, Access.ENTRY)
    w.key(wc.VK_F2)
    require(w.wait_for("包内名称", Access.EDIT).focus, "Alias field not focused")
    w.input.text(value)
    w.button("确定", Access.BUTTON)


def custom(exe, root, out, result):
    a, b, c = (root/name for name in ("one.txt", "two.txt", "three.txt"))
    for p in [a, b, c]:
        p.write_bytes(p.name.encode() + TEXT)
    with launch(exe, ["--compress-files", a, b], root/"profile", out, result) as w:
        begin(w, shell=True)
        alias(w, a.name, "wrong/too/deep")
        w.wait_for("请输入有效的包内名称，可包含一层上级目录。")
        w.shot("01-invalid")
        w.key(wc.VK_ESCAPE)
        w.wait_for("开始压缩")
        alias(w, a.name, "Project\\first.txt")
        w.wait_for("文件  Project/first.txt", Access.ENTRY)
        w.button("取消选择")
        add_path(w, c)
        w.wait_for("共 3 项")
        choose(w, "格式", "ZIPX")
        w.wait_for("当前格式不支持自定义包内名称")
        w.button("开始压缩")
        w.wait_for("此格式不支持自定义包内名称。请还原名称、分别压缩或更换格式。")
        w.shot("02-rejected")
        require(not list(root.glob("*.zipx")), "Unsupported alias was silently discarded")
        choose(w, "格式", "ZIP")
        w.wait_for("文件  Project/first.txt", Access.ENTRY)
        complete(w)
        w.shot("03-created")
    require(all(p.read_bytes() == p.name.encode() + TEXT for p in (a,b,c)), "Input modified")
    result["members"] = strict_zip(root/(root.name+".zip"), {
        "Project/first.txt": a.read_bytes(), b.name: b.read_bytes(), c.name: c.read_bytes()})


if __name__ == "__main__":
    raise SystemExit(main({fn.__name__: fn for fn in (multiple, parents, custom)}))
