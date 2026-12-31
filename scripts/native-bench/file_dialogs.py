"""Real Windows file dialogs on a private desktop. Only open temporary fixtures."""
import argparse
import json
from pathlib import Path
import time
import zipfile

import win32con as wc
import win32gui as gui
import win32process

from files import until
from host import digest, private_app, require, temporary_data
from inputs import WindowInput
from native_access import Access


def exercise(app, paths, report):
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
            require(title in ("打开压缩文件", "选择要识别的文件"), "Only accept open dialogs")
            edits = []

            def visit(child, _):
                if (owned(child) and gui.GetClassName(child) == "Edit"
                        and gui.GetDlgCtrlID(child) == 1148):
                    edits.append(child)
                return True

            gui.EnumChildWindows(dialog, visit, None)
            require(len(edits) == 1 and owned(edits[0]), "Ambiguous file name field")
            names = " ".join(f'"{p}"' for p in selected)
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
