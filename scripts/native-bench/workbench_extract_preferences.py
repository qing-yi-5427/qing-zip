"""Check extraction defaults using isolated profiles, plain ZIPs and native dialogs."""
import win32con as wc

from browser import zip_file, hashes
from creation_controls import seed, read_prefs
from workbench import Access, TEXT, launch, main, require, same_tree, until
from workbench_output import edit
from workbench_scope import roomy

SMART = "智能创建同名目录"
SAVE = "记住解压方式和完成选项"
LABEL = "预计位置  "
LIMITS = "调整深度解压限制"
POLICY = "同名文件 停止并提示"
FIRST = "01.txt"
DATA = {FIRST: TEXT, "02.txt": b"second payload"}


def at(w, path):
    w.wait_for(LABEL + str(path))


def prepared(root, **kwargs):
    sample = zip_file(root, "deck.zip", DATA)
    profile = root/"profile"
    seed(profile, sameFolder=True, overwrite="error", reduceMotion=True, **kwargs)
    return sample, profile


def start(w, target, default):
    w.button("解压到", Access.BUTTON)
    at(w, default)
    edit(w, "保存到", str(target), str(default.parent))
    at(w, target/default.name)


def ordinary(exe, root, out, result):
    sample, profile = prepared(root, deepExtract=True)
    before = hashes([sample])
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for(FIRST, Access.ENTRY)
        roomy(w)
        w.button("解压到", Access.BUTTON)
        w.wait_for(LIMITS)
        w.key(wc.VK_ESCAPE)
        w.button("解压方式", Access.BUTTON)
        w.button("普通解压…", Access.MENU)
        w.absent(LIMITS)
        w.wait_for(SMART)
        w.shot("01-standard")
        at(w, root/sample.stem)
        w.button("解压", Access.BUTTON)
        until(lambda: same_tree(root/sample.stem, DATA), "Ordinary extraction misplaced")
        until(lambda: read_prefs(profile).get("deepExtract") is False, "Deep mode was retained")
        w.button("解压到", Access.BUTTON)
        at(w, root/sample.stem)
        w.absent(LIMITS)
        w.shot("02-reopened")
    require(read_prefs(profile)["sameFolder"] and hashes([sample]) == before,
            "Standard command changed source or directory policy")
    result.update(smartPreserved=True, deepCleared=True)


def tabs(exe, root, out, result):
    sample, profile = prepared(root)
    other = zip_file(root, "other.zip", {"A.txt": TEXT, "B.txt": TEXT})
    before = hashes([sample, other])
    target = root/"local"
    with launch(exe, [sample, other], profile, out, result) as w:
        w.wait_for(other.name, Access.TAB)
        w.button(sample.name, Access.TAB)
        w.wait_for(FIRST, Access.ENTRY)
        roomy(w)
        start(w, target, root/sample.stem)
        w.button(POLICY)
        w.button("为新文件改名", Access.MENU)
        w.button("解压", Access.BUTTON)
        until(lambda: same_tree(target/sample.stem, DATA), "Smart extraction incomplete")
        until(lambda: read_prefs(profile).get("overwrite") == "rename", "Policy was lost")
        w.button("解压到", Access.BUTTON)
        at(w, target/sample.stem)
        w.wait_for("同名文件 为新文件改名")
        w.shot("01-owner")
        w.key(wc.VK_ESCAPE)
        w.button(other.name, Access.TAB)
        w.wait_for("A.txt", Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        at(w, root/other.stem)
        w.shot("02-independent")
        w.key(wc.VK_ESCAPE)
        w.button(sample.name, Access.TAB)
        w.button("解压到", Access.BUTTON)
        at(w, target/sample.stem)
        w.shot("03-back")
    require("local" not in str(read_prefs(profile).get("lastDestination", "")),
            "Session directory persisted")
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for(FIRST, Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        at(w, root/sample.stem)
        w.wait_for("同名文件 为新文件改名")
        w.shot("04-new-session")
    require(hashes([sample, other]) == before and not (root/sample.stem).exists(),
            "Source changed or unexpected output")
    result.update(tabs=2, sessions=2, retainedPolicy="rename")


def opt_out(exe, root, out, result):
    sample, profile = prepared(root)
    before = hashes([sample])
    target = root/"once"
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for(FIRST, Access.ENTRY)
        roomy(w)
        start(w, target, root/sample.stem)
        w.button(SMART)
        at(w, target)
        w.button("完成选项")
        w.button(SAVE)
        w.shot("01-once")
        w.button("解压", Access.BUTTON)
        until(lambda: same_tree(target, DATA), "One-off extraction missing")
        w.button("解压到", Access.BUTTON)
        at(w, root/sample.stem)
        w.shot("02-unchanged")
    require(read_prefs(profile)["sameFolder"] and hashes([sample]) == before,
            "One-off choice became a default")
    result.update(direct=True, remembered=False)


def incomplete(exe, root, out, result, skip):
    sample, profile = prepared(root)
    before = hashes([sample])
    target = root/"conflict"
    target.mkdir()
    previous = b"original target"
    (target/FIRST).write_bytes(previous)
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for(FIRST, Access.ENTRY)
        roomy(w)
        start(w, target, root/sample.stem)
        w.button(SMART)
        at(w, target)
        if skip:
            w.button(POLICY)
            w.button("跳过已有文件", Access.MENU)
        w.button("解压", Access.BUTTON)
        status = "状态  部分完成" if skip else "状态  失败"
        until(lambda: any(i.name.startswith(status) for i in w.ax.snapshot()), status)
        w.shot("01-receipt")
        w.key(wc.VK_ESCAPE)
        w.button("解压到", Access.BUTTON)
        at(w, root/sample.stem)
        w.wait_for(POLICY)
        w.shot("02-unchanged")
    prefs = read_prefs(profile)
    require(prefs["sameFolder"] and prefs["overwrite"] == "error", "Incomplete settings saved")
    require(hashes([sample]) == before, "Archive was modified")
    same_tree(target, {FIRST: previous, **({"02.txt": DATA["02.txt"]} if skip else {})})
    result.update(receipt=status, preserved=True)


def skipped(*args):
    incomplete(*args, skip=True)


def failed(*args):
    incomplete(*args, skip=False)


if __name__ == "__main__":
    raise SystemExit(main(dict(ordinary=ordinary, tabs=tabs, opt_out=opt_out, skipped=skipped,
                               failed=failed)))
