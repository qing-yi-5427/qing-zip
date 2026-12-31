"""Check hidden parent folders, focused outlines and search restoration.

Operate only on generated ZIPs and verified private HWNDs. Do not invoke
system shortcuts, a system clipboard, any file mutation or external tools.
"""
from statistics import median

from PIL import Image
import win32con as wc

from browser import TREE_ITEM, entries, hashes, only, view, zip_file
from browser_scale import fixture
from workbench import Access, launch, main, require, until
from workbench_focus import focus

ROOT = "压缩包根目录"
PARENTS = "显示省略的上级目录"
FIND = "搜索名称或路径"


def locate(w, member):
    w.button(FIND, Access.EDIT)
    until(lambda: focus(w) == [FIND], "Search did not take keyboard focus")
    # Without the first posted character, "arker" also matches parker.txt.
    w.input.text("marker")
    only(w, member)
    w.button(member, Access.ENTRY)
    w.button("选中项的更多操作", Access.BUTTON)
    w.button("定位到所在目录", Access.MENU)
    w.absent("清除搜索")
    only(w, member)
    w.wait_for(ROOT, Access.BUTTON)
    w.wait_for(PARENTS, Access.BUTTON)


def breadcrumbs(exe, root, out, result):
    parts = [f"第{i:02d}层" for i in range(1, 18)]
    member = "/".join(parts + ["marker.txt"])
    sample = zip_file(root, "层次.zip", {member: b"ordinary", "parker.txt": b"peer"})
    original = hashes([sample])
    with launch(exe, [sample], root / "profile", out, result) as w:
        only(w, parts[0] + "/", "parker.txt")
        locate(w, member)
        w.shot("01-deep")
        w.button(PARENTS, Access.BUTTON)
        first = "上 3 级    第14层"
        near = w.wait_for(first, Access.MENU)
        w.shot("02-first-page")
        w.key(wc.VK_END)
        until(lambda: focus(w) == ["更靠近根目录"], "End missed the next page")
        w.submit()
        previous = w.wait_for("更靠近当前目录", Access.MENU)
        require(abs(near.rect[0] - previous.rect[0]) < 3, "Parent menu moved horizontally")
        w.shot("03-second-page")
        w.button("更靠近当前目录", Access.MENU)
        w.wait_for(first, Access.MENU)
        w.key(wc.VK_END)
        w.submit()
        w.button("上 16 级    第01层", Access.MENU)
        only(w, "/".join(parts[:2]) + "/")
        w.absent(PARENTS)
        w.shot("04-parent")
    require(hashes([sample]) == original, "Breadcrumbs changed the archive")
    result.update(originals=original, depth=len(parts))


def compact(exe, root, out, result):
    member = "相同/甲/相同/终点/marker.txt"
    sample = zip_file(root, "重名.zip", {member: b"ordinary", "parker.txt": b"peer"})
    original = hashes([sample])
    with launch(exe, [sample], root / "profile", out, result) as w:
        only(w, "相同/", "parker.txt")
        scale = w.input.scale
        w.input.resize(round(780 * scale), round(525 * scale))
        locate(w, member)
        w.shot("01-narrow")
        w.button(PARENTS, Access.BUTTON)
        w.wait_for("上 3 级    相同", Access.MENU)
        w.wait_for("上 1 级    相同", Access.MENU)
        w.shot("02-duplicate")
        w.button("上 1 级    相同", Access.MENU)
        only(w, "相同/甲/相同/终点/")
        w.shot("03-immediate")
        w.button(ROOT, Access.BUTTON)
        only(w, "相同/", "parker.txt")
        w.absent(PARENTS)
        w.shot("04-root")
    require(hashes([sample]) == original, "Narrow navigation changed the archive")
    result.update(originals=original)


def jump_search(exe, root, out, result):
    members = ["甲/0000.txt", "乙/match-other.txt"]
    members.extend(f"甲/match-{i:05d}.txt" for i in range(20_000))
    sample = fixture(root, "搜索起点.zip", members)
    original = hashes([sample])
    with launch(exe, [sample], root / "profile", out, result) as w:
        only(w, "乙/", "甲/")
        folder = w.ax.point("甲", TREE_ITEM)
        field = w.wait_for(FIND, Access.EDIT).rect
        # The scope control appears when a folder is active. Click within
        # both the old and new search bounds. Wait for explicit field focus
        # before sending characters, without waiting on list completion.
        x = field[0] / w.input.scale + 48
        y = (field[1] + field[3]) / (2 * w.input.scale)
        w.input.click(*folder)
        w.input.click(x, y)
        until(lambda: focus(w) == [FIND], "Jump did not focus the search field")
        w.input.text("match")
        w.wait_for("甲", Access.BUTTON)
        w.wait_for("清除搜索", Access.BUTTON)
        w.wait_for("甲/match-00000.txt", Access.ENTRY)
        w.shot("01-filter")
        w.wheel(20)
        w.shot("02-away", .38)
        result["scrolled"] = [name for name, _ in entries(w)]
        require(len(result["scrolled"]) > 3 and all(
            name.startswith("甲/match-") and name != "甲/match-00000.txt"
            for name in result["scrolled"]), "Query did not scroll away from the start")
        w.button("清除搜索", Access.BUTTON)
        w.wait_for("甲/0000.txt", Access.ENTRY)
        w.shot("03-origin")
        result["restored"] = [name for name, _ in entries(w)]
        require(result["restored"][0] == "甲/0000.txt", "Did not restore the folder origin")
    require(hashes([sample]) == original, "Searching changed the archive")
    result.update(originals=original)


def edge_ink(w, name, stem):
    rect = w.wait_for(name, Access.ENTRY).rect
    shot = w.shot(stem)
    shot["row"] = rect
    with Image.open(w.out / shot["image"]) as source:
        image = source.convert("RGB")
        left, top, _, bottom = rect
        # Exclude the selection check, the icon and the rounded corners.
        # Measure saturated blue along the left side of the visible row.
        x = left + (image.width - shot["client"][2]) // 2
        y = (top + bottom) // 2
        require(4 <= x < image.width - 4 and 5 <= y < image.height - 5,
                "Row edge outside capture")
        return median(max(image.getpixel((i, j))[2] - image.getpixel((i, j))[0]
                          for i in range(x-3, x+4)) for j in range(y-5, y+6))


def outlines(exe, root, out, result, icons):
    name = "01-明细.txt"
    sample = zip_file(root, "键盘焦点.zip", {name: b"one", "02-附录.md": b"two"})
    original = hashes([sample])
    with launch(exe, [sample], root / "profile", out, result) as w:
        w.wait_for(name, Access.ENTRY)
        if icons:
            view(w, "大图标")
            w.wait_for("缩小图标", Access.BUTTON)
        w.button(name, Access.ENTRY)
        until(lambda: focus(w) == [name], "Row was not focused")
        active = edge_ink(w, name, "01-focused")
        w.key(wc.VK_TAB)
        until(lambda: focus(w) == ["主菜单"], "Tab did not leave the list")
        inactive = edge_ink(w, name, "02-tab")
        w.wait_for("选中项的更多操作", Access.BUTTON)
        result.update(active=active, inactive=inactive)
        require(active >= 95 and active - inactive >= 55,
                f"Focused outline was missing or remained on the selected row: {result}")
    require(hashes([sample]) == original, "Tabbing changed the archive")
    result.update(originals=original)


def details(exe, root, out, result):
    outlines(exe, root, out, result, False)


def tiles(exe, root, out, result):
    outlines(exe, root, out, result, True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in
                           (breadcrumbs, compact, jump_search, details, tiles)}))
