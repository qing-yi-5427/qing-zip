"""Private text receipts and nested source labels on a disposable desktop.

Use only a trusted, isolated native binary. Verify its SHA-256 with
QING_TEST_PRIVATE_TEXT_SHA256 as in workbench_preview_selection.py.
The path strings themselves are checked by the Rust pure-memory tests.
Never read the system clipboard, launch Explorer or export a file.
"""
import win32con as wc

from browser import hashes, zip_file
from workbench import Access, TEXT, archive, launch, main, require
from workbench_preview_selection import verify_private


def choose(w, toolbar, command, receipt, stem):
    w.button(toolbar, Access.BUTTON)
    w.wait_for(command, Access.MENU)
    w.shot(stem + "-menu")
    w.button(command, Access.MENU)
    w.wait_for(receipt)
    w.shot(stem + "-receipt")


def archive_paths(exe, root, out, result):
    sample = zip_file(root, "路径示例.zip", {"首页.txt": TEXT, "附录.md": b"second"})
    before = hashes([sample])
    profile = root / "profile"
    with launch(exe, [sample], profile, out, result) as w:
        verify_private(w, exe, profile)
        w.wait_for("首页.txt", Access.ENTRY)
        w.absent("选中项的更多操作")
        choose(w, "压缩包更多操作", "复制压缩包路径", "已复制压缩包路径", "01-archive")
        w.button("首页.txt", Access.ENTRY)
        choose(w, "选中项的更多操作", "复制路径", "已复制包内路径", "02-member")
        w.button("解压选中", Access.BUTTON)
        projected = root/sample.stem/"首页.txt"
        w.wait_for("预计位置  " + str(projected))
        w.button("复制预计路径", Access.BUTTON)
        w.wait_for("已复制预计路径")
        w.shot("02-member-projection")
        # Read back exactly what the private copy put in the app-local slot.
        # This field is never submitted.
        from workbench_edit_menu import choose as edit_command, menu
        menu(w, "保存到")
        edit_command(w, "全选", "保存到")
        menu(w, "保存到", keyboard=True)
        edit_command(w, "粘贴", "保存到")
        w.wait_for("预计位置  " + str(projected/sample.stem/"首页.txt"))
        w.key(wc.VK_ESCAPE)
        _, y = w.ax.point("附录.md", Access.ENTRY)
        left = w.wait_for("附录.md", Access.ENTRY).rect[0] / w.input.scale
        w.input.click(left + 19, y)
        w.wait_for("取消全选", 50002)
        from workbench_list_focus import inspect_selection
        expected = {"首页.txt": True, "附录.md": True}
        require(inspect_selection(w, expected) == expected, "Both files must be selected")
        w.button("选中项的更多操作", Access.BUTTON)
        w.wait_for("复制完整路径", Access.MENU)
        require(not any(i.name == "预览" and i.role == Access.MENU for i in w.ax.snapshot()),
                "Expected a multi-selection")
        w.shot("03-full-menu")
        w.button("复制完整路径", Access.MENU)
        w.wait_for("已复制完整路径")
        w.shot("03-full-receipt")
    require(hashes([sample]) == before and not (root/sample.stem).exists(),
            "Copying path labels changed the source archive or published a file")
    result.update(originals=before, archive_receipt=True, member_receipt=True, projection_receipt=True, multi_receipt=True)


def nested_paths(exe, root, out, result):
    inner = archive({"内页.txt": TEXT})
    middle = archive({"内层.zip": inner})
    sample = zip_file(root, "外层示例.zip", {"中间层.zip": middle})
    before = hashes([sample])
    profile = root / "profile"
    with launch(exe, [sample], profile, out, result) as w:
        verify_private(w, exe, profile)
        for member, next_entry in (("中间层.zip", "内层.zip"), ("内层.zip", "内页.txt")):
            w.button(member, Access.ENTRY)
            w.submit()
            w.wait_for(next_entry, Access.ENTRY)
        require(len([i for i in w.ax.snapshot() if i.role == Access.TAB]) == 3,
                "Expected outer, middle and inner archives")
        choose(w, "压缩包更多操作", "复制压缩包路径", "已复制压缩包路径", "01-archive")
        w.button("内页.txt", Access.ENTRY)
        choose(w, "选中项的更多操作", "复制完整路径", "已复制完整路径", "02-member")
        choose(w, "压缩包更多操作", "打开外层压缩包所在位置", "已核对文件位置（隔离模式）", "03-location")
        w.wait_for("内页.txt", Access.ENTRY)
    require(hashes([sample]) == before, "Nested copy or location check changed the outer archive")
    result.update(originals=before, nested_layers=2, copied_receipts=True, isolated_location=True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (archive_paths, nested_paths)}))
