"""Repair a live inner ZIP using a fresh profile and plain synthetic data.

Only the outer archive and regular fixtures in this process's private root are
used. No clipboard, Shell actions, system dialogs, credentials or writeback.
"""
import win32con as wc

from browser import only, title, zip_file
from creation_controls import seed
from preview import absent
from workbench import Access, ROOT, archive, launch, main, require, same_archive, until
from workbench_encoding_extract import choose
from workbench_output import edit
from workbench_repair_encoding import BAD, GOOD, LABEL, PAYLOAD, make_source, stamp
from workbench_sessions import assert_recent, inside, select_document, tabs
from workbench_tool_return import private


CHILD = "inner.zip"
MIDDLE = "middle.zip"
TRAIL = f" › {MIDDLE} › {CHILD}"
DEFAULT = "inner - 已修复.zip"


def review(w, outer):
    w.wait_for("内层归档  " + str(outer) + TRAIL)
    w.wait_for("修复后保存为", Access.EDIT)
    w.wait_for("未标记的文件名 " + LABEL)
    w.wait_for("开始恢复", Access.BUTTON)
    w.absent("损坏的压缩包")
    absent(w, "qing-zip-member-")


def offer(w, outer):
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("修复内层 ZIP…", Access.MENU)
    review(w, outer)


def fixture(root):
    require(root.resolve(strict=True) == root and root.is_relative_to((ROOT/"evidence").resolve())
            and root.name.startswith("qing-native-") and not any(root.iterdir()),
            "Expected private temporary data")
    broken = root/"seed.zip"
    make_source(broken)
    middle = archive({CHILD: broken.read_bytes(), "peer.txt": b"still here"})
    contents = {MIDDLE: middle, "top.txt": b"original parent"}
    outer = zip_file(root, "document.zip", contents)
    profile = root/"profile"
    seed(profile, reduceMotion=True)
    return outer, contents, broken, profile


def exercise(exe, root, out, result, *, protect):
    outer, contents, broken, profile = fixture(root)
    proposed = root/DEFAULT
    occupied = root/"occupied.zip"
    protected = [outer, broken]
    if protect:
        with occupied.open("xb") as f:
            f.write(b"Never replace this pre-existing ordinary file.")
        protected.append(occupied)
    before = {p.name: stamp(p) for p in protected}
    recovered = root/"restored.zip" if protect else proposed
    with launch(exe, [outer], profile, out, result) as w:
        private(w, exe, profile)
        inside(w, MIDDLE, CHILD)
        select_document(w, CHILD)
        w.submit()
        tabs(w, [outer.name, MIDDLE, CHILD])
        title(w, CHILD)
        choose(w, LABEL, [GOOD, BAD])
        work, = list((profile/"temp").rglob(CHILD))
        require(work.resolve(strict=True).is_relative_to((profile/"temp").resolve())
                and work.read_bytes() == broken.read_bytes(), "Wrong extracted member")
        initial = stamp(work)
        offer(w, outer)
        w.shot("02-inner")
        w.key(wc.VK_ESCAPE)
        only(w, GOOD, BAD)
        require(set(root.iterdir()) == {*protected, profile}, "Cancelling published a file")
        offer(w, outer)
        if protect:
            private_output = work.with_name("not-a-result.zip")
            edit(w, "修复后保存为", str(private_output), str(proposed))
            w.button("开始恢复")
            w.wait_for("请选择工作副本目录以外的保存位置。")
            absent(w, "qing-zip-member-")
            w.absent("打开修复包")
            w.shot("03-protected")
            require(not private_output.exists(), "Published into a transient working directory")
            w.button("调整恢复设置…")
            review(w, outer)
            edit(w, "修复后保存为", str(occupied), str(private_output))
            w.button("开始恢复")
            w.wait_for("这个位置已有文件。请更换修复包的名称或保存位置，原文件已保留。")
            w.absent("打开修复包")
            w.shot("04-collision")
            require(stamp(occupied) == before[occupied.name], "Replaced the existing file")
            w.button("调整恢复设置…")
            review(w, outer)
            edit(w, "修复后保存为", str(recovered), str(occupied))
        w.button("开始恢复")
        w.wait_for("已恢复 1 项  ·  跳过 1 条记录")
        w.wait_for("内层归档  " + str(outer) + TRAIL)
        w.wait_for("原包  已保留")
        w.wait_for("跳过    大小或 CRC 不符", Access.ENTRY)
        w.wait_for("已恢复    " + GOOD, Access.ENTRY)
        w.wait_for("打开修复包", Access.BUTTON)
        absent(w, "qing-zip-member-")
        w.shot("05-result")
        require(stamp(work) == initial, "Repair rewrote the open working copy")
        same_archive(recovered, {GOOD: PAYLOAD})
        result["saved"] = stamp(recovered)
        w.key(wc.VK_ESCAPE)
        only(w, GOOD, BAD)
        w.key(wc.VK_F4)
        tabs(w, [outer.name, MIDDLE])
        until(lambda: not work.exists(), "Inner working copy still live")
        require(stamp(recovered) == result["saved"], "Closing the inner tab removed output")
        w.shot("06-closed")
    require(set(root.iterdir()) == {*protected, profile, recovered}, "Unexpected outputs")
    same_archive(outer, contents)
    same_archive(recovered, {GOOD: PAYLOAD})
    assert_recent(profile, [outer])
    require({p.name: stamp(p) for p in protected} == before, "An original changed")
    result.update(protected=before, member=initial, private_output_rejected=protect,
                  occupied_output_rejected=protect, private_name_hidden=True, codepage=950)


def recover(exe, root, out, result):
    exercise(exe, root, out, result, protect=False)


def retry(exe, root, out, result):
    exercise(exe, root, out, result, protect=True)


def closed(exe, root, out, result):
    outer, contents, broken, profile = fixture(root)
    occupied = root/DEFAULT
    with occupied.open("xb") as file:
        file.write(b"never overwrite")
    protected = [outer, broken, occupied]
    before = {p.name: stamp(p) for p in protected}
    with launch(exe, [outer], profile, out, result) as w:
        private(w, exe, profile)
        inside(w, MIDDLE, CHILD)
        select_document(w, CHILD)
        w.submit()
        title(w, CHILD)
        choose(w, LABEL, [GOOD, BAD])
        work, = list((profile/"temp").rglob(CHILD))
        require(work.read_bytes() == broken.read_bytes(), "Unexpected working copy")
        offer(w, outer)
        w.button("开始恢复", Access.BUTTON)
        warning = "这个位置已有文件。请更换修复包的名称或保存位置，原文件已保留。"
        w.wait_for(warning)
        w.wait_for("调整恢复设置…", Access.BUTTON)
        w.shot("02-live")
        w.key(wc.VK_ESCAPE)
        only(w, GOOD, BAD)
        w.key(wc.VK_F4)
        tabs(w, [outer.name, MIDDLE])
        until(lambda: not work.exists(), "Inner working copy still live")
        w.button("任务", Access.BUTTON)
        label = "恢复 ZIP  ·  " + CHILD
        until(lambda: sum(n.name.startswith(label + "  ·  失败  ·  ")
                          for n in w.ax.snapshot()) == 1, "Missing unique failed repair")
        actions = [n for n in w.ax.snapshot() if n.role == Access.BUTTON and
                   n.name in ("详情  ·  " + label, "详情")]
        require(len(actions) == 1, "Ambiguous failed repair")
        w.button(actions[0].name, Access.BUTTON)
        w.wait_for(warning)
        w.wait_for("内层归档  " + str(outer) + TRAIL)
        w.wait_for("内层归档会话已结束。请重新打开内层压缩包后发起修复。")
        for button in ("调整恢复设置…", "修复 ZIP…", "打开修复包", "重试"):
            w.absent(button)
        absent(w, "qing-zip-member-")
        w.shot("03-closed")
        w.key(wc.VK_ESCAPE)
    require(set(root.iterdir()) == {*protected, profile}, "Unexpected outputs")
    require({p.name: stamp(p) for p in protected} == before, "Input or existing output changed")
    same_archive(outer, contents)
    assert_recent(profile, [outer])
    result.update(protected=before, closed_retry=False, private_name_hidden=True)


if __name__ == "__main__":
    raise SystemExit(main({"recover": recover, "retry": retry, "closed": closed}))
