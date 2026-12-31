"""Check visible copy receipts on a private desktop using the app-local text slot.

Requires QING_TEST_PRIVATE_TEXT_SHA256 for a verified isolated native build.
The exact grouped report text is compared in reports/checksum.rs. No system
clipboard read or write is part of this suite.
"""
import win32con as wc
import win32gui

from host import digest
from workbench import Access, launch, main, require
from workbench_digests import add, focused
from workbench_preview_selection import verify_private


def values(exe, root, out, result):
    path = root / "weekly.txt"
    path.write_bytes(b"Qing-zip weekly report\r\n")
    expected = digest(path)
    profile = root / "profile"
    with launch(exe, [], profile, out, result) as w:
        verify_private(w, exe, profile)
        w.button("工具箱")
        w.button("文件校验值")
        add(w, path)
        w.button("比对值", Access.EDIT)
        focused(w, "比对值")
        w.input.text(expected + " *weekly.txt")
        # WindowInput.text deliberately accepts printable ASCII only.
        # Submit exactly one BMP space to this owned field, without the clipboard.
        w.app.check(w.hwnd)
        win32gui.PostMessage(w.hwnd, wc.WM_CHAR, 0x3000, 1)
        w.record["actions"].append(["WM_CHAR", "U+3000"])
        w.button("计算")
        row = f"SHA256    值一致，文件名不同    {path}"
        w.wait_for(row, Access.ENTRY)
        w.button(row, Access.ENTRY)
        w.button("复制选中的值", Access.BUTTON)
        w.wait_for("已复制校验值")
        w.shot("01-single")
        w.button("复制全部结果", Access.BUTTON)
        w.wait_for("已复制全部校验结果")
        w.shot("02-all")
        w.button("比对校验值", Access.EDIT)
        focused(w, "比对校验值")
        w.input.key(wc.VK_END)
        w.input.key(wc.VK_BACK)
        w.wait_for(f"SHA256    一致    {path}", Access.ENTRY)
        w.shot("03-exact")
    require(digest(path) == expected, "Hash source changed")
    result.update(original=expected, preserved=True, single_receipt=True, all_receipt=True,
                  non_ascii_space_distinguished=True)


def manifest_details(exe, root, out, result):
    sample = root / "成员.txt"
    sample.write_bytes(b"weekly")
    check = root / "sha256sums"
    check.write_text(f"{digest(sample)} *{sample.name}\ninvalid\n", encoding="utf-8")
    before = [digest(p) for p in (sample, check)]
    profile = root / "profile"
    with launch(exe, [], profile, out, result) as w:
        verify_private(w, exe, profile)
        w.button("工具箱")
        w.button("核对 SHA-256 清单")
        focused(w, "清单文件")
        w.input.text(str(check))
        w.button("开始")
        w.wait_for("清单结果  一致 1  ·  清单行无效 1")
        w.absent("第 1 行    一致    成员.txt")
        w.button("复制任务详情", Access.BUTTON)
        w.wait_for("已复制任务详情")
        w.shot("01-issues")
        w.button("显示全部", Access.BUTTON)
        w.wait_for("第 1 行    一致    成员.txt", Access.ENTRY)
        w.shot("02-all")
    require([digest(p) for p in (sample, check)] == before, "Copy changed the inputs")
    result.update(originals=before, issue_receipt=True, toggled_after_copy=True)


def path_focus(exe, root, out, result):
    checked = []
    with launch(exe, [], root / "profile", out, result) as w:
        w.button("工具箱")
        for tool, field in (("分割文件", "来源文件"), ("合并文件", "首卷 .001"),
                            ("核对 SHA-256 清单", "清单文件")):
            w.button(tool, Access.BUTTON)
            focused(w, field)
            w.shot(f"0{len(checked) + 1}-focus")
            w.key(wc.VK_ESCAPE)
            w.wait_for(tool, Access.BUTTON)
            checked.append(field)
    result.update(focused=checked)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (values, manifest_details, path_focus)}))
