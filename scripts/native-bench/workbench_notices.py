"""Exercise clipboard confirmations only on the verified private GPUI fixture.

No shell clipboard, cursor injection or external window is used. All text
and file offers are created and consumed by the one disposable process.
"""
import time

import win32con as wc

from host import digest
from workbench import Access, main, require
from workbench_digests import add
from workbench_drop import BOOK, FIRST, OPEN, drop, fixtures, launch, proof, require_private_copy


def confirmation(w, label):
    item = w.wait_for(label, Access.STATUS)
    require(not item.focus, "A status message stole keyboard focus")
    w.record["actions"].append(["confirmation", label, item.role])
    return item


def scrolling_intake(exe, root, out, result):
    require_private_copy(exe)
    inputs = fixtures(root)
    names = [f"说明-{n:02}.txt" for n in range(14)]
    for name in names:
        (inputs / name).write_bytes(b"ordinary standalone text")
    names.append(BOOK)
    originals = [proof(inputs / name) for name in names]
    label = "已复制诊断"
    with launch(exe, [], inputs.parent, out, result) as w:
        w.wait_for(OPEN, Access.BUTTON)
        drop(w, names)
        first, last = "压缩    " + names[0], "打开    " + BOOK
        w.wait_for(first, Access.ENTRY)
        w.absent(last)
        w.button("复制诊断", Access.BUTTON)
        confirmation(w, label)
        x, y = w.ax.point(first, Access.ENTRY)
        w.wheel(20, x=x, y=y)
        w.wait_for(last, Access.ENTRY)
        w.button(last, Access.ENTRY)
        confirmation(w, label)
        w.shot("01-last")
        x, y = w.ax.point(last, Access.ENTRY)
        w.wheel(-20, x=x, y=y)
        w.wait_for(first, Access.ENTRY)
        confirmation(w, label)
        w.shot("02-first")
        w.key(wc.VK_ESCAPE)
        w.wait_for(OPEN, Access.BUTTON)
        w.absent(label)
        drop(w, [FIRST, BOOK])
        w.wait_for("复制诊断", Access.BUTTON)
        w.absent(label)
        w.shot("03-new-sheet")
        w.key(wc.VK_ESCAPE)
    require(originals == [proof(inputs / name) for name in names], "Scrolling modified inputs")
    result.update(rows=len(names), across_scroll=True, subsequent_form_clear=True)


def preview_and_destination(exe, root, out, result):
    require_private_copy(exe)
    inputs = fixtures(root)
    original = proof(inputs / BOOK)
    copied, target = "已复制预览文本。", "已复制预计路径"
    with launch(exe, [inputs / BOOK], inputs.parent, out, result) as w:
        w.button("首页.txt", Access.ENTRY)
        w.key(wc.VK_SPACE)
        w.button("复制文本", Access.BUTTON)
        confirmation(w, copied)
        w.key(wc.VK_END)
        confirmation(w, copied)
        w.shot("01-last-line")
        original_size = w.app.info(w.hwnd)["client"][2:]
        scale = w.input.scale
        w.input.resize(round(720 * scale), round(490 * scale))
        w.shot("01b-narrow")
        status = confirmation(w, copied)
        require(w.app.info(w.hwnd)["client"][2:] != original_size, "Resize was ignored")
        for button in ("复制文本", "返回列表", "解压此项"):
            left, top, right, bottom = w.wait_for(button, Access.BUTTON).rect
            x0, y0, x1, y1 = status.rect
            require(right <= x0 or left >= x1 or bottom <= y0 or top >= y1,
                    "Feedback covers a footer control")
        w.input.resize(*original_size)
        w.key(wc.VK_ESCAPE)
        w.wait_for("首页.txt", Access.ENTRY)
        w.absent(copied)
        w.key(wc.VK_ESCAPE)
        w.button("解压到", Access.BUTTON)
        w.wait_for("保存到", Access.EDIT)
        w.absent(copied)
        w.absent("正在计算…")
        w.button("复制预计路径", Access.BUTTON)
        confirmation(w, target)
        w.shot("02-predicted")
        w.key(wc.VK_ESCAPE)
        w.wait_for("首页.txt", Access.ENTRY)
        w.absent(target)
        w.button("密码本", Access.BUTTON)
        w.wait_for("还没有保存密码。")
        w.absent(copied)
        w.absent(target)
        w.key(wc.VK_ESCAPE)
    require(proof(inputs / BOOK) == original, "Preview changed the input")
    require(not (inputs / "手册").exists(), "Copying the projection started extraction")
    result.update(preview_confirmed=True, projection_confirmed=True,
                  narrow_footer_visible=True, unrelated_form_clear=True)


def task_report(exe, root, out, result):
    require_private_copy(exe)
    inputs = fixtures(root)
    source = inputs / "report.txt"
    source.write_bytes(b"ordinary report for one private window")
    original = proof(source)
    selected, all_values, details = "已复制校验值", "已复制全部校验结果", "已复制任务详情"
    with launch(exe, [], inputs.parent, out, result) as w:
        w.button("工具箱")
        w.button("文件校验值")
        add(w, source)
        w.button("仅 SHA-256")
        w.button("计算", Access.BUTTON)
        w.wait_for(digest(source))
        w.button(f"SHA256    {source}", Access.ENTRY)
        w.button("复制选中的值", Access.BUTTON)
        confirmation(w, selected)
        start = time.monotonic()
        w.shot("01-selected")
        # The app dismisses a notice after 4.5 s. Cross only the first timer.
        time.sleep(2.0)
        w.button("复制全部结果", Access.BUTTON)
        confirmation(w, all_values)
        w.absent(selected)
        time.sleep(max(0., start + 5.0 - time.monotonic()))
        confirmation(w, all_values)
        w.shot("02-replacement")
        w.button("复制任务详情", Access.BUTTON)
        confirmation(w, details)
        w.absent(all_values)
        w.shot("03-details")
        w.key(wc.VK_ESCAPE)
        w.wait_for("文件校验值", Access.BUTTON)
        w.absent(details)
    require(proof(source) == original, "Reading a report changed the file")
    result.update(replacement_survives_prior_timer=True, report_closed=True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (
        scrolling_intake, preview_and_destination, task_report)}))
