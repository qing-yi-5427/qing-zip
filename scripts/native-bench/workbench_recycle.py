"""E06/E07 isolated refusals. Never submit a file to the Windows Recycle Bin."""
from contextlib import contextmanager
from functools import lru_cache
from hashlib import sha256
import json
from pathlib import Path
import time

import win32con as wc

from host import environment
from workbench import Access, TEXT, archive, launch, main, require, until


MANUAL = "回收原包…"
AUTOMATIC = "解压整包后回收原包…"
CONFIRM = "将原压缩包移到回收站？"
INTENT = "整包解压并通过检查后，将原包移到回收站"
SUBMIT = "解压并回收原包"
DEEP = "深度解压并回收原包"
MANUAL_REFUSAL = "隔离测试保留所有原包。"
AUTO_REFUSAL = "隔离测试保留所有原包，无法执行回收。"
INELIGIBLE = "回收仅适用于完整解压、无歧义且不跳过已有文件的单卷原包。"
ARCHIVE_MENU = "压缩包更多操作"
EXTRACT_MENU = "解压方式"
ENTER_GUARD = "请核对操作，再选择确认按钮。"
FORMAT_BLOCKED = "此格式在普通解压时不支持回收原包。请取消回收后继续。"
ACTIVE_BLOCKED = "请先完成外部编辑或保存并关闭内层标签，再将压缩包移到回收站。"
FIRST = "首页.txt"


@lru_cache(maxsize=1)
def isolated_binary(exe, identity):
    # Refuse old or unreviewed builds lacking the three independent checks.
    data = exe.read_bytes()
    for marker in ("QING_ZIP_ISOLATED", MANUAL_REFUSAL, AUTO_REFUSAL, "隔离模式下未启用系统回收站。",
                   ENTER_GUARD, FORMAT_BLOCKED, ACTIVE_BLOCKED):
        require(marker.encode() in data, "Expected the isolated UI and shell guards")
    return sha256(data).hexdigest()


@contextmanager
def fixture(exe, root, out, result, second, name="原始资料.zip"):
    binary = exe.stat()
    result["isolated_binary"] = isolated_binary(exe, (binary.st_ino, binary.st_size, binary.st_mtime_ns))
    profile = root/"profile"
    env = environment(profile, False, {})
    require(env["QING_ZIP_ISOLATED"] == "1" and Path(env["LOCALAPPDATA"]) == profile/"local"
            and all(Path(env[key]) == profile/"temp" for key in ("TMP", "TEMP", "TMPDIR")),
            "Missing profile isolation")
    folder = root/"inputs"
    folder.mkdir()
    require(Path(name).name == name, "Invalid input name")
    sample = folder/name
    original = archive({FIRST: TEXT, **second})
    with sample.open("xb") as stream:
        stream.write(original)
    before = sample.stat()
    settings = profile/"local"/"qing-zip"/"native"/"settings-v1.json"

    def retained():
        now = sample.stat()
        require(now.st_ino == before.st_ino and now.st_mtime_ns == before.st_mtime_ns
                and sample.read_bytes() == original and list(folder.iterdir()) == [sample],
                "Original replaced, modified or an unexpected output was created")
        recent = json.loads(settings.read_bytes())["preferences"]["recent"]
        return sample in map(Path, recent)

    with launch(exe, [sample], profile, out, result) as w:
        scale = w.input.scale
        w.input.resize(round(1080*scale), round(1060*scale))
        time.sleep(.2)
        w.wait_for(FIRST, Access.ENTRY)
        until(retained, "Source missing from this isolated profile")
        yield w, sample
    require(retained(), "Original record changed on close")
    result.update(original_sha256=sha256(original).hexdigest(), source_identity_unchanged=True,
                  recent_retained=True, output_absent=True)


def manual(exe, root, out, result):
    with fixture(exe, root, out, result, {"末页.txt": TEXT}) as (w, sample):
        for confirm in (False, True):
            w.button(ARCHIVE_MENU, Access.BUTTON)
            w.button(MANUAL, Access.MENU)
            w.wait_for(CONFIRM)
            w.wait_for("原包  " + str(sample))
            w.wait_for("移到回收站", Access.BUTTON)
            if confirm:
                w.button("移到回收站", Access.BUTTON)
                w.wait_for(MANUAL_REFUSAL)
                w.shot("03-isolated")
            else:
                w.shot("01-review")
            w.key(wc.VK_ESCAPE)
            w.wait_for(FIRST, Access.ENTRY)
            w.absent(CONFIRM)
            w.shot("04-retained" if confirm else "02-cancelled")
    result.update(cancelled=True, isolated_refusal=True)


def automatic(exe, root, out, result):
    with fixture(exe, root, out, result, {"末页.txt": TEXT}) as (w, _):
        w.button(FIRST, Access.ENTRY)
        w.button(EXTRACT_MENU, Access.BUTTON)
        w.button(AUTOMATIC, Access.MENU)
        # This explicit command starts with the whole archive even with one row selected.
        w.wait_for("解压范围 整个压缩包")
        w.wait_for(INTENT)
        w.wait_for(SUBMIT, Access.BUTTON)
        w.shot("01-whole")
        w.button(INTENT)
        w.wait_for("解压", Access.BUTTON)
        w.absent(SUBMIT)
        w.button(INTENT)
        w.button("深度解压内层压缩包")
        w.wait_for(DEEP, Access.BUTTON)
        scale = w.input.scale
        w.input.resize(round(750*scale), round(392*scale))
        time.sleep(.2)
        w.ax.point(DEEP, Access.BUTTON)
        w.ax.point("取消", Access.BUTTON)
        submit = w.wait_for(DEEP, Access.BUTTON)
        cancel = w.wait_for("取消", Access.BUTTON)
        require(submit.rect[0] > cancel.rect[2], "Cancel overlaps the recycle action")
        result["compact"] = dict(client=w.app.info(w.hwnd)["client"], cancel=cancel.rect,
                                 submit=submit.rect, scale=scale)
        w.shot("01b-deep-compact")
        w.input.resize(round(1080*scale), round(1060*scale))
        time.sleep(.2)
        w.button("深度解压内层压缩包")
        w.wait_for(SUBMIT, Access.BUTTON)
        w.button("完成选项")
        w.absent("记住解压方式和完成选项")
        w.wait_for(INTENT)
        w.shot("02-visible-when-collapsed")
        w.button(SUBMIT, Access.BUTTON)
        w.wait_for(AUTO_REFUSAL)
        w.shot("03-isolated")
        w.button("解压范围 整个压缩包")
        w.button("已选 1 项", Access.MENU)
        w.wait_for("解压范围 已选 1 项")
        w.button(SUBMIT, Access.BUTTON)
        w.wait_for(INELIGIBLE)
        w.shot("04-selection")
        w.button("解压范围 已选 1 项")
        w.button("整个压缩包", Access.MENU)
        w.wait_for("解压范围 整个压缩包")
        w.button("同名文件 停止并提示")
        w.button("跳过已有文件", Access.MENU)
        w.wait_for("同名文件 跳过已有文件")
        w.absent(INELIGIBLE)
        w.button(SUBMIT, Access.BUTTON)
        w.wait_for(INELIGIBLE)
        w.shot("05-skip")
        w.key(wc.VK_ESCAPE)
        w.wait_for(FIRST, Access.ENTRY)
    result.update(whole_by_default=True, visible_when_collapsed=True, isolated_refusal=True,
                  selection_refused=True, skip_refused=True, footer_tracks_intent=True,
                  compact_footer_no_overlap=True)


def inner(exe, root, out, result):
    with fixture(exe, root, out, result, {"内层.zip": archive({"内部.txt": TEXT})}) as (w, sample):
        w.button("内层.zip", Access.ENTRY)
        w.submit()
        w.wait_for("内部.txt", Access.ENTRY)
        w.button(ARCHIVE_MENU, Access.BUTTON)
        w.wait_for("保存到外层", Access.MENU)
        w.absent(MANUAL)
        w.shot("01-no-manual")
        w.key(wc.VK_ESCAPE)
        w.button(EXTRACT_MENU, Access.BUTTON)
        w.wait_for("解压到…", Access.MENU)
        w.absent(AUTOMATIC)
        w.shot("02-no-automatic")
        w.key(wc.VK_ESCAPE)
        w.button(sample.name, Access.TAB)
        w.wait_for(FIRST, Access.ENTRY)
        w.button(EXTRACT_MENU, Access.BUTTON)
        w.button(AUTOMATIC, Access.MENU)
        w.wait_for(ACTIVE_BLOCKED)
        w.button(SUBMIT, Access.BUTTON)
        w.wait_for(ACTIVE_BLOCKED)
        w.absent(AUTO_REFUSAL)
        w.shot("03-active-parent")
        w.key(wc.VK_ESCAPE)
    result.update(manual_hidden=True, automatic_hidden=True, open_child_blocks_parent=True)


def keyboard(exe, root, out, result):
    with fixture(exe, root, out, result, {"末页.txt": TEXT}) as (w, _):
        w.button(ARCHIVE_MENU, Access.BUTTON)
        w.button(MANUAL, Access.MENU)
        w.wait_for(CONFIRM)
        w.submit()
        w.absent(MANUAL_REFUSAL)
        w.wait_for(CONFIRM)
        w.shot("01-dialog-enter")
        w.key(wc.VK_ESCAPE)
        w.wait_for(FIRST, Access.ENTRY)
        w.button(EXTRACT_MENU, Access.BUTTON)
        w.button(AUTOMATIC, Access.MENU)
        require(w.wait_for("保存到", Access.EDIT).focus, "No focus on the destination")
        w.submit()
        status = w.wait_for(ENTER_GUARD, Access.STATUS)
        require(not status.focus and w.wait_for("保存到", Access.EDIT).focus,
                "Enter must keep the user in the destination field")
        w.absent(AUTO_REFUSAL)
        w.shot("02-field-enter")
        scale = w.input.scale
        w.input.resize(round(720*scale), round(490*scale))
        w.shot("02b-field-compact")
        status = w.wait_for(ENTER_GUARD, Access.STATUS)
        x0, y0, x1, y1 = status.rect
        buttons = [w.wait_for(title, Access.BUTTON).rect for title in ("取消", SUBMIT)]
        result["compact_guard"] = dict(status=status.rect, buttons=buttons,
                                       client=w.app.info(w.hwnd)["client"])
        clear = x1 > x0 and y1 > y0 and all(
            right <= x0 or left >= x1 or bottom <= y0 or top >= y1
            for left, top, right, bottom in buttons)
        w.button(SUBMIT, Access.BUTTON)
        w.wait_for(AUTO_REFUSAL)
        w.key(wc.VK_ESCAPE)
        w.absent(ENTER_GUARD)
    require(clear, "A confirmation covers the footer")
    result.update(manual_enter_blocked=True, field_enter_blocked=True,
                  focus_retained=True, explicit_action_reached_guard=True)


def unsupported(exe, root, out, result):
    with fixture(exe, root, out, result, {"末页.txt": TEXT}, "本地包装.cbz") as (w, _):
        w.button(EXTRACT_MENU, Access.BUTTON)
        w.button(AUTOMATIC, Access.MENU)
        w.wait_for(FORMAT_BLOCKED)
        w.shot("01-before-submit")
        w.button(SUBMIT, Access.BUTTON)
        w.wait_for(FORMAT_BLOCKED)
        w.absent(AUTO_REFUSAL)
        w.button(INTENT)
        w.absent(FORMAT_BLOCKED)
        w.wait_for("解压", Access.BUTTON)
        w.button(INTENT)
        w.wait_for(FORMAT_BLOCKED)
        w.button("深度解压内层压缩包")
        w.wait_for(DEEP, Access.BUTTON)
        w.absent(FORMAT_BLOCKED)
        w.shot("02-deep-validation-required")
        w.key(wc.VK_ESCAPE)
    result.update(ordinary_format_refused=True, withdrawal_clears_reason=True,
                  deep_check_separate=True)


if __name__ == "__main__":
    raise SystemExit(main({f.__name__: f for f in (manual, automatic, inner, keyboard, unsupported)}))
