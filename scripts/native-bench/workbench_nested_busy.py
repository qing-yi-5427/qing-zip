"""N01 private desktop. A failed first listing overlaps a normal extraction.

Two new ordinary ZIPs under one disposable G: workspace. The first
contains a harmless text entry named broken.zip. No absent source,
replacement, context menu, editor, installation, or desktop input.
"""
import hashlib
import zipfile

import win32con as wc
from creation_controls import seed
from workbench import Access, ROOT, Window, archive, hosted_scratch, launch, main, require, until

BAD = b"this member is only ordinary text\n"
PREFIX = "智能解压  ·  payload.zip  ·  "


def payload(i):
    return f"independent item {i:05}\n".encode() * 8


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def busy(exe, root, out, result):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve() == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Use a new empty G: workspace evidence TEMP")
    profile, dest = root / "profile", root / "payload"
    outer, sample = root / "outer.zip", root / "payload.zip"
    count = 17500 if Window.functional_delay >= .1 else 11500
    with outer.open("xb") as file:
        file.write(archive({"broken.zip": BAD, "keep.txt": b"safe contents\n"}))
    with zipfile.ZipFile(sample, "x", zipfile.ZIP_DEFLATED) as z:
        for i in range(count):
            z.writestr(f"payload-{i:05}.txt", payload(i))
    result["planned"] = count
    originals = result["originals"] = {p.name: digest(p) for p in (sample, outer)}
    seed(profile, sameFolder=True, overwrite="error", reduceMotion=True, status=True,
         openAfter=False, closeAfter=False, deepExtract=False, theme="light")

    def exposed():
        return sum(1 for _ in dest.iterdir()) if dest.is_dir() else 0

    def temporary():
        return list((profile / "temp").rglob("broken.zip"))

    with launch(exe, [outer, sample], profile, out, result) as w:
        w.wait_for(outer.name, Access.TAB)
        w.wait_for(sample.name, Access.TAB)
        w.button(sample.name, Access.TAB)
        w.wait_for("payload-00000.txt", Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        w.wait_for("预计位置  " + str(dest))
        w.functional_delay = 0
        w.button("解压", Access.BUTTON)
        w.absent("保存到")
        w.button(outer.name, Access.TAB)
        w.wait_for("keep.txt", Access.ENTRY)
        until(lambda: 0 < exposed() < count, "Extraction never began publishing", 60)
        w.button("broken.zip", Access.ENTRY)
        w.submit()
        w.wait_for("关闭对话框", Access.BUTTON)
        files = temporary()
        require(len(files) == 1 and files[0].resolve(strict=True).is_relative_to(profile)
                and files[0].read_bytes() == BAD, "No generated provisional workspace")
        result["at_failure"] = exposed()
        require(0 < result["at_failure"] < count, "Failed listing did not overlap publication")
        w.shot("01-busy-failure", 0)
        w.key(wc.VK_ESCAPE)
        w.wait_for("keep.txt", Access.ENTRY)
        w.button("任务", Access.BUTTON)
        until(lambda: any(i.name.startswith(PREFIX) and "已完成" in i.name
                          for i in w.ax.snapshot()), "Unrelated task did not finish", 120)
        w.shot("02-independent-success")
        w.button(outer.name, Access.BUTTON)
        w.wait_for("keep.txt", Access.ENTRY)
        require(exposed() == count, "Missing or unexpected output files")
        for i in range(count):
            require((dest / f"payload-{i:05}.txt").read_bytes() == payload(i),
                    f"Unexpected payload {i}")
        result["verified"] = count
        require(all(digest(root / name) == sha for name, sha in originals.items()),
                "Unexpected source change")
        w.key(wc.VK_F10)
        w.button("编辑中的文件", Access.MENU)
        w.wait_for("查找已保留的编辑副本")
        w.shot("03-sessions")
        result["remaining"] = len(temporary())
        require(not result["remaining"], "A provisional copy survived the final unrelated job")
        w.wait_for("当前没有打开的工作副本。")
        w.absent("保存到外层")
        w.key(wc.VK_ESCAPE)
        w.wait_for("keep.txt", Access.ENTRY)
        until(lambda: sorted(i.name for i in w.ax.snapshot() if i.role == Access.TAB)
              == sorted([outer.name, sample.name]), "Unexpected orphan tab")
    require(all(digest(root / name) == sha for name, sha in originals.items()),
            "A parent changed on exit")


if __name__ == "__main__":
    raise SystemExit(main({"busy": busy}))
