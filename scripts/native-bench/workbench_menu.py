"""Check real popup placement, delayed hints and keyboard navigation."""
import time

import win32con as wc

from workbench import Access, TEXT, archive, launch, main, require, until


def popups(exe, root, out, result):
    sample = root/"菜单定位.zip"
    original = archive({"文件.txt": TEXT})
    sample.write_bytes(original)
    with launch(exe, [sample], root/"profile", out, result) as w:
        w.wait_for("文件.txt", Access.ENTRY)
        trigger = w.wait_for("解压方式", Access.BUTTON)
        w.button(trigger.name, trigger.role)
        first = w.wait_for("解压到…", Access.MENU)
        require(first.rect[1] > trigger.rect[3], "Menu overlapped the split button")
        require(abs(first.rect[2] - trigger.rect[2]) <= 14*w.input.scale,
                "Menu is not aligned to its right edge")
        before = w.shot("01-open", .13)
        after = w.shot("02-hover", .93)
        require(before["sha256"] == after["sha256"], "Delayed hint over the visible menu")
        w.key(wc.VK_END)
        require(w.wait_for("批量处理…", Access.MENU).focus, "End did not focus the final action")
        w.key(wc.VK_ESCAPE)
        main_button = w.wait_for("主菜单", Access.BUTTON)
        w.key(wc.VK_F10)
        entry = w.wait_for("打开压缩包", Access.MENU)
        require(entry.rect[1] > main_button.rect[3], "F10 opened over the menu button")
        require(abs(entry.rect[0] - main_button.rect[0]) <= 14*w.input.scale,
                "Keyboard menu followed the stale pointer")
        w.shot("03-keyboard")
        w.key(wc.VK_ESCAPE)
        w.button("新建")
        combo = next(x for x in w.ax.snapshot() if x.name.startswith("格式 "))
        w.button(combo.name)
        items = [x for x in w.ax.snapshot() if x.role == Access.MENU]
        require(len(items) >= 4, "Expected a populated format menu")
        require(abs(items[0].rect[0]-combo.rect[0]) <= 14*w.input.scale, "Format dropdown drifted")
        above = items[0].rect[1] < combo.rect[1]
        require(items[0].rect[1] > combo.rect[3] or above,
                "Initial format item overlaps the control")
        w.shot("04-formats")
        w.key(wc.VK_END)
        last = w.wait_for(items[-1].name, Access.MENU)
        require(last.focus and last.rect[3] <= w.app.info(w.hwnd)["client"][3],
                "End did not scroll to the final format")
        require(last.rect[3] < combo.rect[1] if above else last.rect[1] > combo.rect[3],
                "Scrolling the popup moved it over the control")
        w.shot("04-last-format")
        w.key(wc.VK_ESCAPE)
        w.key(wc.VK_ESCAPE)
        w.wait_for("文件.txt", Access.ENTRY)
        w.input.resize(round(770*w.input.scale), round(395*w.input.scale))
        time.sleep(.22)
        height = w.app.info(w.hwnd)["client"][3]
        w.key(wc.VK_F10)
        w.wait_for("打开压缩包", Access.MENU)
        w.key(wc.VK_END)
        until(lambda: any(x.name == "退出" and x.focus and x.rect[3] <= height
                          for x in w.ax.snapshot()), "End was outside the short window")
        w.shot("05-end")
        w.key(wc.VK_HOME)
        until(lambda: any(x.name == "打开压缩包" and x.focus and x.rect[1] >= 0
                          for x in w.ax.snapshot()), "Home was outside the short window")
        w.shot("06-home")
        w.key(wc.VK_ESCAPE)
        w.wait_for("文件.txt", Access.ENTRY)
    require(sample.read_bytes() == original, "Viewing menus modified the original")
    result.update(trigger=trigger.rect, first_row=first.rect, format_items=len(items),
                  format_opened_above=above, small_height=height, delayed_hint_absent=True)


if __name__ == "__main__":
    raise SystemExit(main({"popups": popups}))
