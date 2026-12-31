"""Verify keyboard review and consent wording, never submit a request.

Only a private Debug build with the isolated fixture will show these initial
reviews. The script checks the real GPUI renderer and UIA tree. It never
invokes Apply or a shell integration action.
"""
from functools import partial

import win32con as wc

from creation_controls import seed
from host import private_app
from workbench import Access, Window, main, require, until
from workbench_appearance import resize
from workbench_focus_windows import SYSTEM, auxiliary, characters


CASES = {
    "recycle": ("关闭“保留初始压缩包”", "允许成功后回收", "移入回收站，不再询问。取消、跳过或无法确认时保留原包。"),
    "enable": ("启用“用 qing-zip 一键解压”", "允许成功后回收", "移入回收站，不再询问。"),
    "keep": ("启用“保留初始压缩包”", "确认更改", "此后使用一键解压时将保留初始压缩包。"),
    "migrate": ("启用“压缩文件夹”", "确认更改", "以下程序的右键入口将迁移至当前程序"),
    "swap": ("保存打开方式", "确认保存", "新增 2 种格式，移除 1 种格式。"),
    "repair": ("修复打开方式", "确认修复", "重新注册已选择的"),
    "remove": ("保存打开方式", "确认保存", "仅移除“打开方式”候选项"),
    "close": ("放弃未保存的更改", "放弃并关闭", "已应用的右键设置会保留。"),
}


def contains(view, text):
    return [item for item in view.ax.snapshot() if text in item.name]


def review(view, mode, result):
    heading, apply_label, detail = CASES[mode]
    view.wait_for(heading)
    apply = view.wait_for(apply_label, Access.BUTTON)
    view.wait_for("取消", Access.BUTTON)
    require(contains(view, detail), "Missing accessible explanation")
    require({it.name for it in view.ax.snapshot() if it.role == Access.BUTTON}
            == {apply_label, "取消"}, "Unexpected controls in review")
    if mode in ("recycle", "keep"):
        require(contains(view, "此偏好由多个副本共用"), "Missing shared setting disclosure")
    if mode in ("repair", "swap"):
        for phrase in ("可用的格式图标", "默认应用仍由 Windows 管理", "文件图标可能保持原样",
                       "以下程序的打开方式将迁移至当前程序"):
            require(contains(view, phrase), f"Missing {phrase}")
    if mode == "swap":
        require(contains(view, "新增，.7z   .rar") and contains(view, "移除，.zip"),
                "Missing add/remove lists")
    if mode == "remove":
        require(contains(view, "移除，.tar") and not contains(view, "格式图标"),
                "Removal should not advertise new icons")
    if mode not in ("close", "remove"):
        require(contains(view, r"其他便携副本\qing-zip.exe"), "Missing previous copy")
    result.update(heading=heading, action=apply_label, wording=detail)
    view.shot("01-review")
    if mode == "repair":
        resize(view, 646, 476)
        names = contains(view, "重新注册，")
        require(len(names) == 1 and ".zip " in names[0].name and ".zealfs" in names[0].name,
                "Missing formats in repair")
        label = names[0]
        header = view.wait_for(heading)
        confirm = view.wait_for(apply_label, Access.BUTTON)
        top = label.rect[1]
        view.shot("02-compact")
        view.key(wc.VK_END)
        until(lambda: view.wait_for(label.name).rect[1] < top, "End must scroll the review")
        bottom = view.wait_for(label.name).rect[1]
        require(view.wait_for(apply_label, Access.BUTTON).rect == confirm.rect,
                "The approval control moved with the review")
        require(view.wait_for(heading).rect == header.rect, "Review title moved during scroll")
        view.shot("03-end")
        view.key(wc.VK_HOME)
        until(lambda: view.wait_for(label.name).rect[1] == top, "Home must restore the start")
        view.key(wc.VK_NEXT)
        until(lambda: view.wait_for(label.name).rect[1] < top, "Page Down did not move the review")
        view.key(wc.VK_PRIOR)
        until(lambda: view.wait_for(label.name).rect[1] == top, "Page Up did not restore the start")
        result.update(top=top, bottom=bottom, footer=confirm.rect)
    require(apply.enabled is not False, "Review action unavailable")
    view.key(wc.VK_ESCAPE)
    view.absent(apply_label)
    view.wait_for("文件关联", Access.TAB)
    view.wait_for("隔离运行，未读取或更改 Windows 设置。")
    view.absent("Windows 默认应用")
    view.shot("04-cancelled")
    result.update(cancelled=True)


def exercise(exe, root, out, result, *, mode):
    record = {}
    result["runs"] = [record]
    profile = root/"profile"
    seed(profile, theme="dark" if mode in ("recycle", "remove", "repair", "enable") else "light")
    with private_app(exe, [], profile, record, extra_env={"QING_ZIP_TEST_REVIEW": mode}) as app:
        w = Window(app, out, record)
        w.button("工具箱")
        w.button("搜索工具", Access.EDIT)
        characters(w, "搜索工具", "文件关联")
        w.wait_for("找到 1 个工具")
        w.button("文件关联", Access.BUTTON)
        with auxiliary(w, SYSTEM) as tool:
            review(tool, mode, result)


if __name__ == "__main__":
    raise SystemExit(main({mode: partial(exercise, mode=mode) for mode in CASES}))
