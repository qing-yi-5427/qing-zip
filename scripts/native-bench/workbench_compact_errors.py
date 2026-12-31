"""Check empty-password validation in the compact creation window, without entering secrets."""
from functools import partial
import time

from workbench import Access, TEXT, main, require, until
from workbench_compact import traced
from workbench_compact_sizes import resize, seed

MESSAGE = "请填写密码，或取消设置密码。"


def check(exe, root, out, result, theme):
    seed(root / "profile", theme=theme, reduceMotion=True)
    source = root / ("用户资料-" + "普通长文件名" * 8 + ".txt")
    source.write_bytes(TEXT)
    result["views"] = []
    with traced(exe, ["--compress-files", source], root, out, result) as w:
        w.wait_for("开始压缩", Access.BUTTON)
        resize(w, (740, 724))
        w.button("设置密码")
        w.wait_for("密码", Access.EDIT)
        resize(w, (480, 440))
        w.button("开始压缩", Access.BUTTON)
        w.wait_for(MESSAGE)

        def visible():
            group = {i.name: i for i in w.ax.snapshot()
                     if i.name in ("密码", MESSAGE, "开始压缩", "取消")}
            if len(group) != 4 or not group["密码"].focus:
                return None
            field = group["密码"].rect
            alert = group[MESSAGE].rect
            footer = min(group[key].rect[1] for key in ("取消", "开始压缩"))
            # The footer includes a 14-pixel inset above the buttons.
            if (field[1] >= 103 * w.input.scale and field[3] <= alert[1]
                    and alert[3] <= footer - 14 * w.input.scale):
                return {k: v.rect for k, v in group.items()}
            return None

        for index, height in enumerate((440, 332, 260, 440)):
            if index:
                resize(w, (480, height))
            until(visible, "Error or focused editor is clipped")
            w.shot(f"{index:02}-{height}")
            view = visible()
            require(view, "Lost validation during resize")
            result["views"].append(view)

        w.wheel(-8, x=64, y=236)
        time.sleep(.3)
        require(not visible(), "Manual scrolling did not leave the invalid field")
        w.button("开始压缩", Access.BUTTON)
        until(visible, "Resubmitting did not restore the same error")
        result["retry"] = visible()
    require(source.read_bytes() == TEXT and not list(root.glob("*.zip")), "Unexpected write")


if __name__ == "__main__":
    raise SystemExit(main({theme: partial(check, theme=theme) for theme in ("light", "dark")}))
