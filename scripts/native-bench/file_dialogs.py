"""Real Windows file dialogs on a private desktop. Only open temporary fixtures."""
import argparse
import json
from pathlib import Path
import time
import zipfile

import win32con as wc
import win32gui as gui
import win32process

from files import TITLE, until
from host import digest, private_app, require, temporary_data
from inputs import WindowInput
from native_access import Access


def exercise(app, paths, report):
    root = paths[0].parent.parent
    main = app.hwnd()
    ax = Access(app, main)
    inputs = WindowInput(app, main)

    def click(name):
        inputs.click(*ax.point(name, Access.BUTTON))

    def choose(label, title, selected=()):
        click(label)
        dialog = app.hwnd(10, lambda x: gui.GetClassName(x) == "#32770"
                          and gui.GetWindowText(x) == title)
        time.sleep(.35)
        app.check(dialog)

        def owned(child):
            return (gui.IsChild(dialog, child) and gui.IsWindowVisible(child)
                    and win32process.GetWindowThreadProcessId(child)[1] == app.pid)

        if selected:
            require(all(p.is_relative_to(root) and p.parent.is_dir() for p in selected),
                    "Picker input outside temporary fixtures")
            save = title == "新建压缩包"
            folder = title == "选择文件夹"
            if save:
                require(len(selected) == 1 and not selected[0].exists(), "Unexpected save target")
            elif folder:
                require(len(selected) == 1 and selected[0].is_dir(), "Unexpected folder")
            else:
                require(all(p in paths for p in selected), "Unexpected source")
            # Explorer-style open, modern save and folder controls use different IDs.
            ids = (1152,) if folder else (1001, 1148)
            edits = []

            def visit(child, _):
                if (owned(child) and gui.GetClassName(child) == "Edit"
                        and gui.GetDlgCtrlID(child) in ids):
                    edits.append(child)
                return True

            gui.EnumChildWindows(dialog, visit, None)
            require(len(edits) == 1 and owned(edits[0]), "Ambiguous file name field")
            names = str(selected[0]) if save or folder else " ".join(f'"{p}"' for p in selected)
            require(gui.SendMessage(edits[0], wc.WM_SETTEXT, 0, names), "Cannot set file names")
        app.check(dialog)
        button = gui.GetDlgItem(dialog, wc.IDOK if selected else wc.IDCANCEL)
        require(owned(button) and gui.GetClassName(button) == "Button", "Unexpected dialog button")
        gui.PostMessage(button, wc.BM_CLICK, 0, 0)
        until(app, lambda: dialog not in app.windows(), "Waiting for file dialog", timeout=8)
        time.sleep(.25)
        report["events"].append([title, [p.name for p in selected]])

    choose("打开压缩包", "打开压缩文件")
    ax.find("智能选择")
    choose("智能选择", "选择要识别的文件")
    click("新建压缩包")
    choose("文件", "选择文件")
    choose("文件夹", "选择文件夹")
    choose("选择输出目录", "选择文件夹")
    choose("选择文件名", "新建压缩包")
    ax.find("共 0 项")
    click("取消")
    choose("智能选择", "选择要识别的文件", paths[1:])
    ax.find("打开    第二份.zip")
    ax.find("压缩    说明.txt")
    inputs.key(wc.VK_ESCAPE)
    choose("打开压缩包", "打开压缩文件", paths[:2])
    for path in paths[:2]:
        until(app, lambda: any(x.name.startswith(f"关闭标签  ·  {path.name}")
                               for x in ax.snapshot()), f"Missing tab for {path.name}", timeout=10)

    # Confirm the extraction location after cancelling, then changing the directory.
    target = root / "解压 结果"
    target.mkdir()
    click("解压到")
    choose("选择输出目录", "选择文件夹")
    ax.find("预计位置  " + str(paths[1].with_suffix("")))
    choose("选择输出目录", "选择文件夹", [target])
    expected = target / paths[1].stem
    ax.find("预计位置  " + str(expected))
    click("解压")
    item = expected / "样本.txt"

    def extracted():
        try:
            return item.is_file() and item.read_bytes() == paths[1].name.encode()
        except PermissionError:
            return False  # Visible entry, writer has not released the file yet.

    until(app, extracted, "Unexpected extracted data", timeout=12)
    require([p for p in target.rglob("*") if p.is_file()] == [item], "Unexpected extraction")
    report["extracted"] = digest(item)
    click("主页")
    click("新建压缩包")
    choose("文件", "选择文件", paths[-1:])
    ax.find("共 1 项")
    proposed = root / "另存 新包.zip"
    choose("选择文件名", "新建压缩包", [proposed])
    choose("选择文件名", "新建压缩包")
    folder = root / "压缩 结果"
    folder.mkdir()
    choose("选择输出目录", "选择文件夹", [folder])
    output = folder / proposed.name
    require(not output.exists() and not proposed.exists(), "Picker created an archive")
    click("开始压缩")
    until(app, lambda: any(output.name in x.name and "已完成" in x.name for x in ax.snapshot()),
          "Archive creation did not finish", timeout=15)
    require(not proposed.exists() and list(folder.iterdir()) == [output], "Wrong archive location")
    with zipfile.ZipFile(output) as z:
        require(z.namelist() == [paths[-1].name] and z.read(paths[-1].name) == paths[-1].read_bytes(),
                "Unexpected ZIP contents")
    report["created"] = digest(output)

    home = main
    inputs.key(wc.VK_F6)
    main = app.hwnd(12, lambda h: h != home and gui.GetWindowText(h) == TITLE)
    ax = Access(app, main)
    inputs = WindowInput(app, main)
    choose("右侧 选择文件夹", "选择文件夹", [paths[0].parent])
    until(app, lambda: any(i.name.startswith("右侧 说明.txt ") for i in ax.snapshot()),
          "Missing local row", timeout=8)
    choose("左侧 打开压缩包  Ctrl+O", "选择压缩包", [paths[0]])
    until(app, lambda: any(i.name.startswith("左侧 样本.txt ") for i in ax.snapshot()),
          "Missing archive row", timeout=8)
    app.check(main)
    gui.PostMessage(main, wc.WM_CLOSE, 0, 0)
    until(app, lambda: main not in app.windows(), "Close F6")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    exe = args.candidate.resolve(strict=True)
    require(exe.name == "qing-zip.exe" and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Expected a native qing-zip build")
    args.out.mkdir(parents=True, exist_ok=False)
    report = dict(complete=False, sha256=digest(exe), events=[])
    try:
        with temporary_data() as root:
            folder = root / "多选 文件"
            folder.mkdir()
            paths = [folder / name for name in ("第一份.zip", "第二份.zip", "说明.txt")]
            for path in paths[:2]:
                with zipfile.ZipFile(path, "x") as archive:
                    archive.writestr("样本.txt", path.name)
            paths[-1].write_bytes(b"ordinary file")
            before = {p.name: digest(p) for p in paths}
            with private_app(exe, [], root / "profile", report) as app:
                exercise(app, paths, report)
            require(before == {p.name: digest(p) for p in folder.iterdir()}, "Fixtures changed")
            report["complete"] = True
    finally:
        (args.out / "receipt.json").write_text(json.dumps(report, ensure_ascii=False, indent=2),
                                               encoding="utf8")


if __name__ == "__main__":
    main()
