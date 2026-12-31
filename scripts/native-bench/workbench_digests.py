"""Use disposable files and inspect UIA values. Never write to the desktop clipboard."""
from hashlib import md5, sha1, sha256
import time
from zlib import crc32

import win32con as wc

from host import digest
from workbench import Access, launch, main, require, same_tree, until


def focused(w, name):
    until(lambda: any(row.role == Access.EDIT and row.name == name and row.focus
                      for row in w.ax.snapshot()), f"Expected focus in {name}")


def add(w, source):
    w.button("输入路径")
    focused(w, "文件或文件夹")
    w.input.text(str(source))
    w.button("加入清单")
    w.wait_for("计算",Access.BUTTON)


def single(exe,root,out,result):
    path = root/"weekly report.txt"
    payload = b"Qing-zip\r\n" * 985
    path.write_bytes(payload)
    expected = {"CRC32":f"{crc32(payload):08x}", "MD5":md5(payload).hexdigest(),
                "SHA1":sha1(payload).hexdigest(),"SHA256":sha256(payload).hexdigest()}
    with launch(exe,[],root/"profile",out,result) as w:
        w.button("工具箱")
        w.button("文件校验值")
        w.wait_for("更多算法")
        common = {x.name for x in w.ax.snapshot() if x.role == 50002}
        require(common==set(expected),"Check default hashes")
        w.shot("01-common")
        add(w,path)
        w.button("比对值",Access.EDIT)
        focused(w, "比对值")
        w.input.text(expected["SHA256"].upper()+" *other.txt")
        w.button("计算")
        w.wait_for(f"SHA256    值一致，文件名不同    {path}",Access.ENTRY)
        w.wait_for("复制选中的值")
        w.wait_for("复制全部结果")
        w.wait_for("复制任务详情")
        for name,value in expected.items():
            w.wait_for(value)
            if name!="SHA256":
                w.wait_for(f"{name}    {path}",Access.ENTRY)
        w.button(f"SHA256    值一致，文件名不同    {path}",Access.ENTRY)
        w.shot("02-filename")
        w.button("比对校验值",Access.EDIT)
        focused(w, "比对校验值")
        w.input.key(wc.VK_END)
        for _ in range(len(" *other.txt")):
            w.input.key(wc.VK_BACK)
        w.wait_for(f"SHA256    一致    {path}",Access.ENTRY)
        w.shot("03-matched")
        w.input.text("X")
        w.wait_for("请输入一个完整校验值，或粘贴校验清单中的一行。")
        w.shot("04-format")
        w.key(wc.VK_ESCAPE)
        w.wait_for("文件校验值",Access.BUTTON)
    require(digest(path)==expected["SHA256"], "Changed checksum input")
    result.update(digests=expected,same_hash_different_name=True,source_preserved=True)


def chooser(exe,root,out,result):
    path = root/"data.bin"
    path.write_bytes(b"abc")
    sums = {"BLAKE3":"6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85",
            "SHA256":digest(path)}
    with launch(exe,[],root/"profile",out,result) as w:
        w.button("工具箱")
        w.button("文件校验值")
        w.button("更多算法")
        w.wait_for("全选算法")
        algorithms = [x.name for x in w.ax.snapshot() if x.role==50002]
        require(len(algorithms)==len(set(algorithms)) and len(algorithms)>4 and
                set(sums).issubset(algorithms), "Incomplete algorithm list")
        w.button("全选算法")
        w.shot("01-all")
        w.button("清除选择")
        w.button("仅 SHA-256")
        w.button("BLAKE3")
        w.wheel(9)
        w.button("收起算法")
        w.wait_for("BLAKE3")
        w.wait_for("更多算法")
        add(w,path)
        w.button("比对值",Access.EDIT)
        focused(w, "比对值")
        w.input.text("SHA-256 (data.bin) = "+"a"*64)
        w.shot("02-custom")
        w.button("计算")
        w.wait_for(f"SHA256    不一致    {path}", Access.ENTRY)
        w.wait_for(f"BLAKE3    {path}", Access.ENTRY)
        for value in sums.values():
            w.wait_for(value)
        require(len([x for x in w.ax.snapshot() if x.role==Access.ENTRY])==2,
                "Unselected algorithm calculated")
        w.shot("03-different")
    require(digest(path)==sums["SHA256"], "Changed digest input")
    result.update(algorithms=algorithms,digests=sums,different=True,source_preserved=True)


def tree(exe,root,out,result):
    folder = root/"inputs"
    (folder/"包含空格 目录").mkdir(parents=True)
    (folder/"empty").mkdir()
    expected = {"one.txt":b"Root\n","包含空格 目录/one.txt":b"Nested\n","book.md":b"Another"}
    for name,payload in expected.items():
        (folder/name).write_bytes(payload)
    with launch(exe,[],root/"profile",out,result) as w:
        w.button("工具箱")
        w.button("文件校验值")
        add(w,folder)
        w.button("仅 SHA-256")
        w.button("计算")
        for name,payload in expected.items():
            w.wait_for(f"SHA256    {folder/name}",Access.ENTRY)
            w.wait_for(sha256(payload).hexdigest())
        require(len([x for x in w.ax.snapshot() if x.role==Access.ENTRY])==3, "Wrong file count")
        w.shot("01-folder")
        w.key(wc.VK_ESCAPE)
        w.button("文件校验值")
        add(w,folder/"empty")
        w.button("计算")
        w.wait_for("没有可计算的普通文件。")
        w.shot("02-empty")
    same_tree(folder,expected)
    result.update(checked_files=len(expected),empty_not_counted=True,source_preserved=True)


def manifest(exe,root,out,result):
    folder = root/"check"
    folder.mkdir()
    data = {"中文 条目.txt":b"yes","broken.txt":b"different"}
    for name,payload in data.items():
        (folder/name).write_bytes(payload)
    outside = root/"outside.txt"
    outside.write_bytes(b"Outside")
    control = digest(outside)
    expected = sha256(data["中文 条目.txt"]).hexdigest()
    manifest = folder/"sha256sums"
    lines = ["# comments and blank lines count towards original line numbers","",
             f"{expected} *中文 条目.txt", f"SHA256 (broken.txt) = {expected}",
             f"{expected} *absent.txt", "invalid-line", f"{control} *../outside.txt"]
    raw = "\r\n".join(lines).encode("utf-8-sig")
    manifest.write_bytes(raw)
    with launch(exe,[],root/"profile",out,result) as w:
        w.button("工具箱")
        w.button("核对 SHA-256 清单")
        focused(w, "清单文件")
        w.input.text(str(manifest))
        time.sleep(.16)
        w.button("开始")
        w.wait_for("清单结果  一致 1  ·  不一致 1  ·  缺失 1  ·  清单行无效 2")
        w.wait_for("第 4 行    不一致    broken.txt", Access.ENTRY)
        w.wait_for("第 5 行    缺失    absent.txt", Access.ENTRY)
        w.wait_for("第 7 行    清单行无效    ../outside.txt",Access.ENTRY)
        w.absent("第 3 行    一致    中文 条目.txt")
        w.shot("01-problems")
        w.button("显示全部")
        w.wait_for("第 3 行    一致    中文 条目.txt",Access.ENTRY)
        w.shot("02-all")
        w.button("仅看问题")
        w.absent("第 3 行    一致    中文 条目.txt")
        w.key(wc.VK_ESCAPE)
        manifest.write_bytes((lines[2]+"\n").encode("utf-8"))
        w.button("核对 SHA-256 清单")
        focused(w, "清单文件")
        w.input.text(str(manifest))
        time.sleep(.16)
        w.button("开始")
        w.wait_for("清单结果  一致 1")
        w.absent("仅看问题")
        w.shot("03-match")
    require(digest(outside)==control, "Outside file modified")
    same_tree(folder,dict(data,sha256sums=(lines[2]+"\n").encode("utf-8")))
    result.update(matched=1,changed=1,missing=1,invalid=2,outside_rejected=True,
                  original_lines=True,source_preserved=True)


def search(exe,root,out,result):
    with launch(exe,[],root/"profile",out,result) as w:
        w.button("工具箱")
        w.button("搜索工具",Access.EDIT)
        focused(w, "搜索工具")
        w.input.text("sha-256   HASH")
        w.wait_for("文件校验值")
        w.absent("核对 SHA-256 清单")
        w.absent("分割文件")
        w.shot("01-alias")
        w.submit()
        w.wait_for("比对值")
        w.key(wc.VK_ESCAPE)
        w.button("清除搜索")
        w.wait_for("文件校验值")
        w.wait_for("分割文件")
        w.button("搜索工具",Access.EDIT)
        focused(w, "搜索工具")
        w.input.text("absent-alias")
        w.absent("文件校验值")
        w.submit()
        w.wait_for("搜索工具")
        w.shot("02-empty")
        w.button("清除搜索")
        w.wait_for("核对 SHA-256 清单")
        w.button("搜索工具",Access.EDIT)
        focused(w, "搜索工具")
        w.input.text("001")
        w.wait_for("合并文件")
        w.absent("分割文件")
        w.shot("03-join")
        w.button("清除搜索")
        focused(w, "搜索工具")
        w.input.text("multipart")
        w.wait_for("创建分卷压缩包")
        w.submit()
        focused(w, "分卷大小")
        w.input.text("25")
        w.shot("04-multipart")
        w.key(wc.VK_ESCAPE)
        w.wait_for("创建分卷压缩包")
        w.button("清除搜索")
        focused(w, "搜索工具")
        w.input.text("RAR5")
        w.wait_for("格式支持")
        w.submit()
        w.wait_for("格式与能力")
        w.key(wc.VK_ESCAPE)
        w.button("清除搜索")
        for name in ["压缩预设","批量深度解压","文件关联","右键菜单","性能测试"]:
            w.wait_for(name, Access.BUTTON)
        w.shot("05-all")
    result.update(queries=5,clear=True,enter_opens_filtered=True,volume_focus=True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__:case for case in (single,chooser,tree,manifest,search)}))
