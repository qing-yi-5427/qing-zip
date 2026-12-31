"""Check the immediate toolbar verbs, guarded fallback and numbered ZIP output."""
import warnings
import zipfile

import win32con as wc

from browser import hashes, zip_file
from creation_controls import seed, read_prefs
from workbench import Access, TEXT, archive, launch, main, require, same_tree, until
from workbench_scope import roomy

MENU = "解压方式"
HERE = "智能解压到当前文件夹"
ORIGINAL = {"card.txt": TEXT, "other.txt": b"another member"}


def toolbar(exe, root, out, result, *, smart, deep):
    profile = root/"profile"
    seed(profile, sameFolder=smart, deepExtract=deep, reduceMotion=True, theme="light")
    data = ORIGINAL if not deep else {
        "outer.txt": TEXT, "nested.zip": archive({"note.txt": b"inside"})
    }
    sample = zip_file(root, "box.zip", data)
    before = hashes([sample])
    verb = "深度解压" if deep else ("智能解压" if smart else "解压到此处")
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for(next(iter(data)), Access.ENTRY)
        button = w.wait_for(verb, Access.BUTTON)
        other = w.wait_for("解压到", Access.BUTTON)
        require(button.rect[2] < other.rect[0], "Immediate action overlaps destination button")
        w.shot("01-toolbar")
        w.button(verb, Access.BUTTON)
        if deep:
            target = root/"box"
            until(lambda: len(list(target.rglob("*.txt"))) == 2, "Missing deep output", 25)
            actual = {p.relative_to(target).as_posix(): p.read_bytes()
                      for p in target.rglob("*") if p.is_file()}
            require(actual.get("outer.txt") == TEXT and len(actual) == 2 and
                    any(k.split("/")[-1] == "note.txt" and v == b"inside"
                        for k, v in actual.items()), "Deep payload mismatch")
        elif smart:
            until(lambda: same_tree(root/"box", data), "Missing automatic enclosing folder")
        else:
            until(lambda: all((root/n).read_bytes() == v for n, v in data.items()),
                  "Direct output not beside original")
            require(not (root/"box").exists(), "Direct command added a wrapper")
        w.absent("保存到")
        w.shot("02-result")
    require(hashes([sample]) == before, "Immediate command changed original")
    result.update(verb=verb, source=before, recursive=deep, preserved=True)


def smart(*args):
    toolbar(*args, smart=True, deep=False)


def direct(*args):
    toolbar(*args, smart=False, deep=False)


def deep(*args):
    toolbar(*args, smart=True, deep=True)


def filter_only(exe, root, out, result):
    sample = zip_file(root, "search.zip", ORIGINAL)
    before = hashes([sample])
    with launch(exe, [sample], root/"profile", out, result) as w:
        w.wait_for("card.txt", Access.ENTRY)
        w.button("搜索名称或路径", Access.EDIT)
        w.input.text("card")
        w.absent("other.txt")
        w.wait_for("card.txt", Access.ENTRY)
        w.shot("01-filter")
        w.button(MENU, Access.BUTTON)
        items = [i.name for i in w.ax.snapshot() if i.role == Access.MENU]
        verb = next(i for i in items if i.rstrip("…") == HERE)
        w.button(verb, Access.MENU)
        try:
            w.wait_for("解压范围 整个压缩包")
        finally:
            dest = root/sample.stem
            result["beforeReview"] = hashes(dest.glob("*.txt"))
            require(not result["beforeReview"], "Filter silently extracted unselected entries")
        w.wait_for("搜索仅筛选显示内容。未选择项目，将解压整个压缩包。")
        w.shot("02-scope")
        require(not (root/sample.stem).exists(), "Filter silently broadened to all")
        w.key(wc.VK_ESCAPE)
        w.button("card.txt", Access.ENTRY)
        w.wait_for("解压选中", Access.BUTTON)
        w.button(MENU, Access.BUTTON)
        w.button(HERE, Access.MENU)
        until(lambda: same_tree(root/sample.stem, {"card.txt": TEXT}),
              "Selected output mismatch")
        w.shot("03-selection")
    same_tree(root/sample.stem, {"card.txt": TEXT})
    require(hashes([sample]) == before, "Changed source")
    result.update(reviewed=True, selected=1, source=before)


def folder(exe, root, out, result):
    sample = zip_file(root, "pack.zip", {"part/doc.txt": TEXT, "root.txt": b"outside"})
    before = hashes([sample])
    with launch(exe, [sample], root/"profile", out, result) as w:
        w.button("part/", Access.ENTRY)
        w.key(wc.VK_RETURN)
        w.wait_for("part/doc.txt", Access.ENTRY)
        w.button(MENU, Access.BUTTON)
        w.button(HERE + "…", Access.MENU)
        until(lambda: any(i.name.startswith("解压范围 当前目录") and "part" in i.name
                          for i in w.ax.snapshot()), "Missing folder confirmation")
        w.shot("01-folder")
        w.button("解压", Access.BUTTON)
        until(lambda: same_tree(root/sample.stem, {"part/doc.txt": TEXT}), "Wrong folder output")
        w.shot("02-result")
    same_tree(root/sample.stem, {"part/doc.txt": TEXT})
    require(hashes([sample]) == before, "Changed source")
    result.update(reviewed=True, folder="part", source=before)


def numbered(exe, root, out, result):
    profile = root/"profile"
    seed(profile, sameFolder=True, overwrite="skip", deepExtract=True, reduceMotion=True)
    sample = root/"catalog.zip"
    with warnings.catch_warnings(), zipfile.ZipFile(sample, "x", zipfile.ZIP_DEFLATED) as z:
        warnings.filterwarnings("ignore", r"Duplicate name", UserWarning)
        z.writestr("card.txt", TEXT)
        z.writestr("card.txt", b"later payload")
    before = hashes([sample])
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for("card (1).txt", Access.ENTRY)
        w.wait_for("card (2).txt", Access.ENTRY)
        w.wait_for("编号解压", Access.BUTTON)
        w.wait_for("已为 2 个重名条目编号。此归档只读。")
        roomy(w)
        w.button("压缩包更多操作", Access.BUTTON)
        w.wait_for("检查完整性", Access.MENU)
        for action in ("回收原包…", "压缩包注释…", "修复 ZIP…", "添加或更新…"):
            w.absent(action)
        w.shot("00-read-only")
        w.key(wc.VK_ESCAPE)
        w.wait_for("编号解压", Access.BUTTON)
        w.button(MENU, Access.BUTTON)
        w.wait_for(HERE + "…", Access.MENU)
        w.absent("整包深度解压…")
        w.absent("解压整包后回收原包…")
        w.button(HERE + "…", Access.MENU)
        w.wait_for("同名文件  为新文件改名")
        w.absent("深度解压内层压缩包")
        w.button("完成选项")
        w.absent("记住解压方式和完成选项")
        w.absent("整包解压并通过检查后，将原包移到回收站")
        w.shot("01-numbered")
        w.button("解压", Access.BUTTON)
        dest = root/sample.stem
        until(lambda: len(list(dest.glob("*.txt"))) == 2, "Missing numbered output")
        w.shot("02-result")
    files = sorted(dest.iterdir())
    same_tree(dest, {"card (1).txt": TEXT, "card (2).txt": b"later payload"})
    prefs = read_prefs(profile)
    require(prefs["overwrite"] == "skip" and prefs["deepExtract"] and hashes([sample]) == before,
            "Numbering changed preferences or input")
    result.update(output=hashes(files), source=before, numbered=True,
                  numbered_entries=2, read_only_menu=True)


if __name__ == "__main__":
    raise SystemExit(main({f.__name__: f for f in (filter_only, smart, direct, deep, folder, numbered)}))
