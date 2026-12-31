"""Exercise the GPUI destination browser and nested extraction from disposable ZIPs."""
import time

import win32con as wc

from browser import hashes, zip_file
from creation_controls import seed
from workbench import Access, TEXT, launch, main, require, same_tree, until
from workbench_output import edit

HERE = "当前位置  "
LABEL = "预计位置  "
OPEN = "子文件夹"
PICKER = "选择目标文件夹"
ENTER = "进入所选目录"
CURRENT = "使用当前目录"
SELECTED = "使用所选目录"
DATA = {"list.txt": TEXT, "card.bin": b"\x02\x00"}


def child(name):
    return "文件夹  " + name


def at(w, base):
    w.wait_for(HERE + str(base))
    w.wait_for(PICKER)


def visible(w, name, enabled):
    until(lambda: w.wait_for(name, Access.BUTTON).enabled == enabled,
          f"Incorrect availability of {name}")


def begin(w, root, top, sample):
    w.wait_for("list.txt", Access.ENTRY)
    w.button("解压到", Access.BUTTON)
    w.wait_for(LABEL + str(root/sample.stem))
    edit(w, "保存到", str(top), str(root))
    w.wait_for(LABEL + str(top/sample.stem))
    w.button(OPEN, Access.BUTTON)
    at(w, top)


def navigate(exe, root, out, result):
    profile = root/"profile"
    seed(profile, sameFolder=True, theme="dark", reduceMotion=True)
    sample = zip_file(root, "report.zip", DATA)
    before = hashes([sample])
    top = root/"projects"
    target = top/"绘图"/"导出"
    target.mkdir(parents=True)
    (top/"Archive").mkdir()
    (top/"ignore.txt").write_bytes(TEXT)
    with launch(exe, [sample], profile, out, result) as w:
        w.ax.request_enablement()
        begin(w, root, top, sample)
        w.absent(child("ignore.txt"))
        visible(w, ENTER, False)
        w.button(child("绘图"))
        visible(w, ENTER, True)
        w.wait_for(SELECTED, Access.BUTTON)
        w.shot("01-list")
        w.key(wc.VK_RIGHT)
        at(w, target.parent)
        w.key(wc.VK_DOWN)
        w.wait_for(SELECTED, Access.BUTTON)
        w.button(ENTER, Access.BUTTON)
        at(w, target)
        w.wait_for("当前目录没有子文件夹。")
        w.shot("02-empty")
        w.key(wc.VK_LEFT)
        at(w, target.parent)
        w.button("上一级", Access.BUTTON)
        at(w, top)
        w.button(child("绘图"))
        w.button(ENTER, Access.BUTTON)
        at(w, target.parent)
        w.button(child("导出"))
        w.submit()
        w.wait_for(LABEL + str(target/sample.stem))
        w.absent(PICKER)
        require(w.wait_for("保存到", Access.EDIT).focus, "Destination focus lost")
        require(not (target/sample.stem).exists(), "Browsing created output")
        w.shot("03-chosen")
        w.button("解压", Access.BUTTON)
        until(lambda: same_tree(target/sample.stem, DATA), "Selected destination mismatch")
        w.shot("04-finished")
    require(hashes([sample]) == before and (top/"ignore.txt").read_bytes() == TEXT,
            "Browsing modified an input")
    same_tree(top, {"ignore.txt": TEXT, **{"绘图/导出/report/"+k:v for k, v in DATA.items()}})
    result.update(depth=2, chosen=True, preserved=True)


def refresh(exe, root, out, result):
    sample = zip_file(root, "set.zip", DATA)
    before = hashes([sample])
    top = root/"locations"
    top.mkdir()
    for i in range(1004):
        (top/f"child-{i:04}").mkdir()
    with launch(exe, [sample], root/"profile", out, result) as w:
        begin(w, root, top, sample)
        w.wait_for(child("child-0000"))
        names = [i.name for i in w.ax.snapshot() if i.name.startswith("文件夹  child-")]
        require(0 < len(names) < 24, "Folders are not virtualized")
        w.key(wc.VK_END)
        w.wait_for(child("child-1003"))
        w.wait_for(SELECTED, Access.BUTTON)
        w.shot("01-last")
        (top/"child-1004").mkdir()
        w.key(wc.VK_F5)
        w.wait_for(CURRENT, Access.BUTTON)
        w.wait_for(child("child-0000"))
        w.key(wc.VK_END)
        w.wait_for(child("child-1004"))
        w.shot("02-refreshed")
        w.key(wc.VK_RIGHT)
        at(w, top/"child-1004")
        w.button(CURRENT, Access.BUTTON)
        w.wait_for(LABEL + str(top/"child-1004"/sample.stem))
        w.shot("03-current")
        w.button("上一级", Access.BUTTON)
        w.wait_for(LABEL + str(top/sample.stem))
        w.button(OPEN, Access.BUTTON)
        at(w, top)
        w.key(wc.VK_END)
        w.wait_for(SELECTED, Access.BUTTON)
        w.key(wc.VK_ESCAPE)
        w.wait_for(LABEL + str(top/sample.stem))
        w.shot("04-cancel")
        w.key(wc.VK_ESCAPE)
    require(hashes([sample]) == before and len(list(top.iterdir())) == 1005,
            "Wrong root or source changed")
    require(not any(p.is_file() for p in top.rglob("*")),
            "Cancelled browser created output")
    result.update(initial=1004, refreshed=1005, first_view=len(names))


def compact(exe, root, out, result):
    sample = zip_file(root, "test.zip", DATA)
    before = hashes([sample])
    top = root/"temp"
    target = top/"ok"
    target.mkdir(parents=True)
    with launch(exe, [sample], root/"profile", out, result) as w:
        w.ax.request_enablement()
        w.wait_for("list.txt", Access.ENTRY)
        w.input.resize(round(w.input.scale*760), round(w.input.scale*455))
        time.sleep(.18)
        w.button("解压到", Access.BUTTON)
        edit(w, "保存到", "relative", str(root))
        visible(w, OPEN, False)
        edit(w, "保存到", str(top), "relative")
        visible(w, OPEN, True)
        w.button(OPEN, Access.BUTTON)
        at(w, top)
        w.button(child("ok"))
        w.shot("01-compact")
        w.button(SELECTED, Access.BUTTON)
        w.wait_for(LABEL + str(target/sample.stem))
        w.shot("02-compact-restored")
        w.key(wc.VK_ESCAPE)
    require(hashes([sample]) == before and not list(target.iterdir()), "Unexpected side effects")
    result.update(compact=True, relativeDisabled=True)


if __name__ == "__main__":
    raise SystemExit(main({f.__name__: f for f in (navigate, refresh, compact)}))
