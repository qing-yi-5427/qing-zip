"""Read-only reviews when an explicit recycle choice meets a name conflict."""
from functools import partial
import time

import win32con as wc

from workbench import Access, TEXT, main, require
from workbench_output import edit
from workbench_recycle import (
    AUTOMATIC, AUTO_REFUSAL, EXTRACT_MENU, FIRST, INTENT, SUBMIT, fixture,
)


def review(exe, root, out, result, *, policy, expected, change=False):
    # The fixture checks the isolated UI, input and desktop-service guards.
    # Never activate the final button. Keep existing test files untouched.
    with fixture(exe, root, out, result, {"末页.txt": TEXT}) as (w, sample):
        destination = root/"received"
        destination.mkdir()
        target = destination/FIRST
        original = b"existing file"
        target.write_bytes(original)
        identity = target.stat()
        w.button(EXTRACT_MENU, Access.BUTTON)
        w.button(AUTOMATIC, Access.MENU)
        w.wait_for(INTENT)
        w.button("智能创建同名目录")
        edit(w, "保存到", str(destination), str(sample.parent))
        w.wait_for("预计位置  " + str(destination))
        w.button("同名文件 停止并提示")
        w.button(policy, Access.MENU)
        w.button("查看同名文件", Access.BUTTON)
        w.wait_for("同名文件核对")
        w.wait_for("目标位置  " + str(target))
        w.absent(expected)
        w.shot("01-conflict")
        w.key(wc.VK_ESCAPE)
        w.wait_for(INTENT)
        if change:
            # Choose another ordinary, empty destination after the first
            # preview. No existing file is moved or deleted for this case.
            alternate = root/"new-target"
            alternate.mkdir()
            edit(w, "保存到", str(alternate), str(destination))
            w.wait_for("预计位置  " + str(alternate))
        w.button(SUBMIT, Access.BUTTON)
        w.wait_for("同名文件核对")
        w.wait_for("回收原包  " + str(sample))
        w.wait_for("全部文件解压并通过检查后，才会将原包移到回收站。")
        w.wait_for(expected, Access.BUTTON)
        if change:
            w.wait_for("没有发现同名目标。")
            w.wait_for("上次核对后清单已变化，请以此次结果为准。")
        else:
            w.wait_for("目标位置  " + str(target))
        w.shot("02-explicit")
        scale = w.input.scale
        w.input.resize(round(720*scale), round(492*scale))
        time.sleep(.2)
        final = w.wait_for(expected, Access.BUTTON)
        cancel = w.wait_for("取消", Access.BUTTON)
        require(final.rect[0] > cancel.rect[2] and not final.focus,
                "Unsafe default focus or overlapping actions")
        w.submit()
        w.wait_for(expected, Access.BUTTON)
        w.absent(AUTO_REFUSAL)
        w.shot("03-enter-blocked")
        w.key(wc.VK_ESCAPE)
        w.wait_for(SUBMIT, Access.BUTTON)
        w.key(wc.VK_ESCAPE)
        w.wait_for(FIRST, Access.ENTRY)
    now = target.stat()
    require(target.read_bytes() == original and now.st_ino == identity.st_ino
            and now.st_mtime_ns == identity.st_mtime_ns and list(destination.iterdir()) == [target],
            "Conflict target changed")
    if change:
        require(not list(alternate.iterdir()), "Extraction started in the new directory")
    result.update(action=expected, explicitCancel=True, implicitEnterBlocked=True, writes=0)


if __name__ == "__main__":
    raise SystemExit(main({
        "replace": partial(review, policy="核对后替换，仅限本次", expected="替换并回收原包"),
        "rename": partial(review, policy="为新文件改名", expected="改名解压并回收原包"),
        "cleared": partial(review, policy="为新文件改名", expected=SUBMIT, change=True),
    }))
