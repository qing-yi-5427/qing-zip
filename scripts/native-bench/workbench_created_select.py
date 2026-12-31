"""Open the selected new ZIP in the same private workbench, no Shell calls."""
import win32con as wc

from creation_controls import add_path, click
from workbench import Access, TEXT, launch, main, require, same_archive
from workbench_many_results import RESULT, VERIFIED, detail, inspect_item, put, stamps, tall


def selected(exe, root, out, result):
    folder = root / "src"
    folder.mkdir()
    files = [folder / n for n in ("01-alpha.txt", "02-beta.txt")]
    for n, file in enumerate(files):
        put(file, bytes([n]) + TEXT)
    before = stamps(files)
    outputs = [folder / (p.name + ".zip") for p in files]
    # Only launch a regular workbench. A compact task would hand off to another process.
    with launch(exe, [], root / "profile", out, result) as w:
        tall(w, 1000)
        w.button("新建压缩包")
        w.wait_for("开始压缩", Access.BUTTON)
        for file in files:
            add_path(w, file)
        click(w, "每个来源单独压缩")
        w.button("开始压缩", Access.BUTTON)
        w.wait_for("按计划创建", Access.BUTTON)
        require(set(folder.iterdir()) == set(files), "Unexpected early publication")
        w.button("按计划创建", Access.BUTTON)
        w.wait_for("分别压缩  ·  2 个压缩包  ·  已完成", Access.BUTTON)
        w.button("任务", Access.BUTTON)
        w.button("详情", Access.BUTTON)
        w.wait_for(RESULT, Access.BUTTON)
        w.wait_for("已创建 2 / 2 个压缩包  ·  检查通过 2 个")
        frozen = stamps(outputs)
        for src, target in zip(files, outputs, strict=True):
            same_archive(target, {src.name: src.read_bytes()})
        w.key(wc.VK_END)
        selected_zip = outputs[-1]
        row = VERIFIED + "   " + selected_zip.name
        expected = row + "\n" + str(selected_zip)
        require(detail(w, row, selected_zip) == expected, "End did not select the last ZIP")
        inspect_item(w, selected_zip, VERIFIED)
        require(detail(w, row, selected_zip) == expected, "Selection lost after closing child")
        w.shot("01-selected")
        w.button("打开新包", Access.BUTTON)
        w.wait_for(files[-1].name, Access.ENTRY)
        w.absent(files[0].name)
        w.shot("02-opened")
    require(set(folder.iterdir()) == set(files + outputs), "Unexpected folder contents")
    require(before == stamps(files) and frozen == stamps(outputs), "Source or output changed")
    result.update(member=files[-1].name, expected_zip=selected_zip.name, outputs=frozen,
                  sources_unchanged=True, archives_unchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({"selected": selected}))
