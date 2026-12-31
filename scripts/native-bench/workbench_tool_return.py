"""Private, offline workbench checks for async toolbox focus and About.

The updater case only enters qing-zip's guarded isolation branch. It never
presses a website or release link. No archive, OS shortcut, clipboard,
association, network request or external viewer is needed.
"""
import win32api
import win32con as wc

from host import environment
from workbench import Access, launch, main, require, until
from workbench_focus_windows import expect_focus


SEARCH = "搜索工具"
NOTICE = "隔离模式不连接网络检查更新，也不会打开系统浏览器。"
STACK = "qing-zip 是一款本地归档管理器，使用 Rust 和 GPUI 构建。"
TERMS = "第三方引擎与依赖分别适用随软件提供的许可。可在程序目录中的 licenses 下查看来源、许可原文及说明。"


def private(w, exe, profile):
    w.app.check(w.hwnd)
    require(w.app.exe == exe.resolve() and w.app.profile == profile.resolve()
            and w.record["desktop"].startswith("QzBench") and not w.record["webview_instrumented"]
            and (profile/".qing-bench").read_bytes() == b"isolated-v1"
            and environment(profile, False, {})["QING_ZIP_ISOLATED"] == "1"
            and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Expected the native fixture on a private desktop")


def catalog(exe, root, out, result):
    profile = root/"profile"
    with launch(exe, [], profile, out, result) as w:
        private(w, exe, profile)
        w.button("工具箱")
        w.button(SEARCH, Access.EDIT)
        expect_focus(w, SEARCH)
        w.input.text("RAR5")
        for i in range(2):
            w.wait_for("格式支持", Access.BUTTON)
            w.absent("恢复 RAR")
            w.absent("分割文件")
            expect_focus(w, SEARCH)
            w.submit()
            w.wait_for("格式与能力")
            def complete():
                names = [item.name for item in w.ax.snapshot()]
                return all(any(n.startswith(label) for n in names)
                           for label in ("当前引擎  ", "可读取  ", "可创建  "))
            until(complete, "No completed capability report")
            w.shot(f"{i+1}-formats")
            w.key(wc.VK_ESCAPE)
            w.wait_for(SEARCH, Access.EDIT)
            w.wait_for("格式支持", Access.BUTTON)
            w.wait_for("清除搜索", Access.BUTTON)
            w.absent("分割文件")
            w.shot(f"{i+1}-returned")
            # Do not click or type anywhere if focus was lost.
            expect_focus(w, SEARCH)
            w.input.text("q")
            w.wait_for("未找到工具", Access.STATUS)
            expect_focus(w, SEARCH)
            w.key(wc.VK_BACK)
            w.wait_for("格式支持", Access.BUTTON)
        w.key(wc.VK_ESCAPE)
        w.absent("清除搜索")
        w.wait_for("分割文件", Access.BUTTON)
        w.shot("3-cleared")
    result.update(async_reports=2, keyboard_return=True, typing_verified=True, cleared=True)


def open_menu(w, action):
    w.button("主菜单")
    w.button(action, Access.MENU)


def isolated_help(exe, root, out, result):
    # Independently check the displayed version against the tested PE, including
    # prior release builds whose version differs from the current checkout.
    info = win32api.GetFileVersionInfo(str(exe), "\\")
    ms, ls = info["FileVersionMS"], info["FileVersionLS"]
    version = f"{ms >> 16}.{ms & 0xffff}.{ls >> 16}"
    profile = root/"profile"
    with launch(exe, [], profile, out, result) as w:
        private(w, exe, profile)
        open_menu(w, "关于 qing-zip")
        w.wait_for("版本  " + version + "    Windows x64")
        w.wait_for("项目代码  MIT License")
        w.wait_for(STACK)
        w.wait_for(TERMS)
        w.wait_for("项目主页", Access.BUTTON)
        w.wait_for("版本记录", Access.BUTTON)
        w.shot("01-about")
        w.button("检查更新", Access.BUTTON)
        w.wait_for("当前版本  " + version)
        w.wait_for(NOTICE)
        w.absent("在浏览器中查看正式版")
        w.absent("最新正式版")
        w.shot("01-about-check")
        w.key(wc.VK_ESCAPE)
        w.wait_for("项目代码  MIT License")
        w.wait_for("版本记录", Access.BUTTON)
        w.absent(NOTICE)
        w.key(wc.VK_ESCAPE)
        w.wait_for("主菜单")
        for i in range(2):
            open_menu(w, "检查更新")
            w.wait_for("当前版本  " + version)
            w.wait_for(NOTICE)
            w.absent("在浏览器中查看正式版")
            w.absent("最新正式版")
            require(not any(n.name.startswith("最新正式版  ") for n in w.ax.snapshot()),
                    "Version result present in isolation")
            w.shot(f"0{i+2}-offline")
            w.key(wc.VK_ESCAPE)
            w.wait_for("主菜单")
            w.absent(NOTICE)
        open_menu(w, "使用说明")
        w.wait_for("Ctrl + O  打开压缩包")
        w.wait_for("Ctrl + F  搜索文件名或查找工具")
        w.absent(NOTICE)
        w.shot("04-help")
        w.key(wc.VK_ESCAPE)
        w.wait_for("主菜单")
    result.update(version=version, stack="Rust + GPUI", code_license="MIT",
                  isolated_check_notices=3, about_return=True, external_actions=False)


if __name__ == "__main__":
    raise SystemExit(main({"catalog": catalog, "isolated_help": isolated_help}))
