"""Review the native brand and controls at normal and narrow window widths."""
from functools import partial
import time

import win32con as wc

from creation_controls import seed
from workbench import Access, TEXT, archive, launch, main, require


def resize(w, width, height):
    w.input.resize(round(width*w.input.scale), round(height*w.input.scale))
    time.sleep(.18)


def inspect(exe, root, out, result, *, theme):
    profile = root/"profile"
    seed(profile, theme=theme)
    with launch(exe, [], profile, out, result) as w:
        w.wait_for("打开压缩包", Access.BUTTON)
        w.shot("01-home")
        resize(w, 734, 518)
        w.button("新建压缩包", Access.BUTTON)
        w.wait_for("开始压缩", Access.BUTTON)
        w.shot("02-dialog")
        w.key(wc.VK_ESCAPE)
        w.wait_for("打开压缩包", Access.BUTTON)
        w.shot("03-compact")
    sample = root/"项目归档 · 冬季.zip"
    payload = archive({"交付清单.txt": TEXT, "校验记录.md": TEXT[:25],
                       "海报/海边.txt": TEXT[:91], "历史版本/清单.txt": TEXT,
                       "资料.zip": archive({"资料.txt": TEXT})})
    sample.write_bytes(payload)
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for("交付清单.txt", Access.ENTRY)
        w.shot("04-archive")
        resize(w, 734, 518)
        w.wait_for("添加或更新  Ins", Access.BUTTON)
        w.wait_for("检查完整性  Ctrl+T", Access.BUTTON)
        w.absent("操作")
        w.button("交付清单.txt", Access.ENTRY)
        w.shot("05-selection")
        w.button("解压选中", Access.BUTTON)
        w.wait_for("保存到", Access.EDIT)
        w.shot("06-extract")
        w.key(wc.VK_ESCAPE)
        w.wait_for("交付清单.txt", Access.ENTRY)
    require(sample.read_bytes() == payload and not (root/"交付清单.txt").exists(),
            "Browsing or cancelling changed files")
    result.update(theme=theme, unchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({theme: partial(inspect, theme=theme) for theme in ("light", "dark")}))
