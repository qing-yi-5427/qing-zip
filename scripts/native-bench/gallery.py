"""Write a local, linked visual comparison using original unmodified PNGs."""
from __future__ import annotations

import argparse
from pathlib import Path
from urllib.parse import quote

from audit_pair import validate
from host import digest, require
from verify import read, validate_capture, validate_run


SCENES = {
    "initial": "打开归档",
    "sort_desc": "按名称倒序",
    "extract_menu": "解压方式菜单",
    "first_dialog": "首个普通解压弹窗",
    "dismiss": "关闭弹窗",
    "settings": "设置",
    "tools": "工具箱",
    "files": "返回文件",
    "narrow": "缩小客户区",
    "restore": "还原客户区",
    "search_focus": "聚焦搜索",
    "search": "搜索唯一结果",
    "clear": "清空搜索",
    "light": "浅色",
    "dark": "深色",
}
ROLES = {"baseline": "0.18.0", "candidate": "原生候选"}


def section(title, paths, folder):
    cells = []
    for role, label in ROLES.items():
        path = paths[role].resolve(strict=True)
        require(path.is_relative_to(folder), "All sources must be within this evidence folder")
        link = quote(path.relative_to(folder).as_posix())
        cells.append(f"[![{label} {title}]({link})]({link})")
    return [f"### {title}", "", "| 0.18.0 | 原生候选 |", "| --- | --- |",
            "| " + " | ".join(cells) + " |", ""]


def write(path, paired, gui):
    data = read(paired)
    require(not data["diagnostic"], "A development copy cannot serve as the Release gallery")
    findings = validate(paired, data, validate_capture)
    folder = path.resolve().parent
    lines = ["# qing-zip 同机窗口对照", "",
             "点击图片打开原尺寸 PNG。两版均使用独立目录和未切到前台的 Windows 窗口。"
             "图中可能包含本机临时路径，仅供本地审阅。", "",
             f"工作台客户区 {data['client'][0]}×{data['client'][1]} 物理像素。"
             "快捷解压各自使用默认窗口尺寸。交互图取首次重放，当前画面可能仍有轻微过渡。", "",
             f"交互回执 SHA-256 `{digest(paired)}`", ""]
    for role, label in ROLES.items():
        lines += [f"{label} 程序 SHA-256 `{data['builds'][role]['sha256']}`", ""]
    if findings:
        lines += [f"需复核的记录共 {sum(findings.values())} 项，详见配套交互回执。", ""]
    added = set()
    for receipt in gui:
        run = read(receipt)
        validate_run(receipt, run)
        require(run["platform"] == data["platform"] and
                run["controls"]["client_pixels"] == data["client"] and
                all(run["builds"][r]["package"] == data["builds"][r]["package"] for r in ROLES),
                "Mixed machines, geometry or builds in gallery")
        for case, title in (("home", "主页"), ("quick", "快捷解压完成")):
            if case not in run["controls"]["cases"]:
                continue
            require(case not in added, "Duplicated gallery scene")
            added.add(case)
            paths = {r: receipt.parent / f"{case}-00-calibration-{r}.png" for r in ROLES}
            if all(p.is_file() for p in paths.values()):
                lines += section(title + "（校准）", paths, folder)
            else:
                lines += [f"### {title}", "", "缺少成对窗口图像，保留空缺。", ""]
    for case, count in (("archive", "121 项"), ("large", "十万项")):
        if case not in data["cases"]:
            continue
        lines += [f"## {count} ZIP", ""]
        for name, title in SCENES.items():
            paths = {r: paired.parent / f"{case}-{r}-01-{name}.png" for r in ROLES}
            lines += section(count + " · " + title, paths, folder)
    with path.open("x", encoding="utf-8") as file:
        file.write("\n".join(lines))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--paired", type=Path, required=True)
    parser.add_argument("--gui", type=Path, nargs="+", default=[])
    parser.add_argument("--out", type=Path, required=True,
                        help="New .md in the common parent of the evidence subdirectories")
    args = parser.parse_args()
    require(args.out.suffix.lower() == ".md", "Expected a Markdown output")
    write(args.out, args.paired, args.gui)


if __name__ == "__main__":
    main()
