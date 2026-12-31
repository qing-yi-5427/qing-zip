"""Inspect native file artwork in disposable light and dark browser views."""
from __future__ import annotations

import win32con as wc

from browser import drag, entries, hashes, only, view
from browser_scale import fixture
from workbench import Access, launch, main, require, until


def families(exe, root, out, result):
    # Only inert text is stored. Never open, run or export any of these rows.
    files = [
        "01 项目/内部说明.txt", "02 资料归档.7z", "03 阅读说明.txt", "04 合同初稿.docx",
        "05 年度支出.xlsx", "06 方案演示.pptx", "07 参考资料.pdf", "08 应用代码.rs",
        "09 插画源稿.psd", "10 弦乐.flac", "11 旅程.mp4", "12 系统映像.iso",
        "13 模块.dll", "14 配置.toml", "15 未知格式.dat",
        "16 合同签收凭证及补充材料与电子发票2026年末对账单.pdf.ExE",
        "17 工作室冬季图册原片与源文件.7z.001",
    ]
    source = fixture(root, "文件类型.zip", files)
    original = hashes([source])
    root_members = ["01 项目/", *files[1:]]
    with launch(exe, [source], root / "profile", out, result) as w:
        w.wait_for("01 项目/", Access.ENTRY)
        w.button("浅色模式", Access.BUTTON)
        w.wait_for("深色模式", Access.BUTTON)
        initial = entries(w)
        require(len(initial) >= 8, "Not enough list rows for artwork review")
        bright = w.shot("01-light-list")
        view(w, "大图标")
        only(w, *root_members)
        light = w.shot("02-light-grid")
        view(w, "平铺子目录")
        only(w, *root_members, files[0])
        w.shot("03-light-flat")
        w.button("深色模式", Access.BUTTON)
        only(w, *root_members, files[0])
        w.shot("04-dark-flat")
        view(w, "平铺子目录")
        only(w, *root_members)
        dark = w.shot("05-dark-grid")
        lo = w.wait_for("缩小图标", Access.BUTTON).rect
        hi = w.wait_for("放大图标", Access.BUTTON).rect
        y = (lo[1] + lo[3]) / 2
        scale = w.input.scale
        start, end = (lo[2] + 6 * scale, y), (hi[0] - 6 * scale, y)
        for a, b, size in [(start, end, 256), (end, start, 80)]:
            drag(w, a, b)
            w.wait_for(f"图标大小 {size} 像素")
            w.wait_for("01 项目/", Access.ENTRY)
            w.shot(f"05-dark-{size}")
        only(w, *root_members)
        view(w, "详细信息")
        until(lambda: entries(w) == initial, "Icon and theme changes moved list targets")
        night = w.shot("06-dark-list")
        w.key(wc.VK_END)
        for item in files[-2:]:
            w.wait_for(item, Access.ENTRY)
        w.shot("07-extensions")
        w.input.resize(round(780 * scale), round(525 * scale))
        w.key(wc.VK_END)
        for item in files[-2:]:
            w.wait_for(item, Access.ENTRY)
        w.shot("08-narrow")
        require(dark["sha256"] != light["sha256"] and bright["sha256"] != night["sha256"],
                "Theme switch did not change both screenshots")
    require(hashes([source]) == original, "The sample changed during artwork review")
    result.update(originals=original, families=len(root_members), initial=initial)


if __name__ == "__main__":
    raise SystemExit(main({"families": families}))
