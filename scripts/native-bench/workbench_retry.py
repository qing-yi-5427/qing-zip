"""Retry an encrypted extraction at a new destination, using one explicit fixture password."""
import win32con as wc

from workbench import Access, KEY, TEXT, launch, main, require, until


def edited_destination(exe, root, out, result):
    source = root/"project"
    source.mkdir()
    (source/"file.txt").write_bytes(TEXT)
    path = root/"project.zip"
    profile = root/"profile"
    with launch(exe, ["--compress-folder",source], profile, out, result) as w:
        w.button("设置密码")
        for field in ("密码","确认密码"):
            w.button(field,Access.EDIT)
            w.input.text(KEY)
        w.button("开始压缩")
        w.wait_for("查看结果")
    before = path.read_bytes()
    target = root/"result"
    target.mkdir()
    require(str(target).isascii(),"Expected ASCII temporary directory")
    with launch(exe,[path],profile,out,result) as w:
        w.button("解压到",Access.BUTTON)
        require(w.wait_for("保存到",Access.EDIT).focus,"Destination did not get focus")
        w.input.text(str(target))
        w.button("解压", Access.BUTTON)
        w.wait_for("需要密码")
        w.key(wc.VK_ESCAPE)
        w.button("任务",Access.BUTTON)
        w.button("详情",Access.BUTTON)
        w.button("重试位置",Access.EDIT)
        w.key(wc.VK_END)
        w.input.text("\\alternate")
        w.shot("01-edited")
        w.button("输入密码",Access.BUTTON)
        w.wait_for("需要密码")
        w.key(wc.VK_ESCAPE)
        w.wait_for("重试位置", Access.EDIT)
        w.button("输入密码",Access.BUTTON)
        require(w.wait_for("密码",Access.EDIT).focus,"Password field not focused")
        w.input.text(KEY)
        w.button("继续")
        until(lambda:(target/"alternate/project/file.txt").read_bytes()==TEXT, "Missing revised target")
        w.shot("02-finished")
    require(not (target/"project/file.txt").exists(),"Original destination received data")
    require(path.read_bytes()==before,"Source changed")
    result.update(known_password=True, updated_destination=True, cancel_kept_changes=True)


if __name__ == "__main__":
    raise SystemExit(main({"edited_destination":edited_destination}))
