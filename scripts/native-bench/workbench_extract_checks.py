"""Ordinary extract projection, conflict barriers and focus in a private job.

Each case owns a new empty evidence directory. No global input, clipboard,
shell verbs, installed profiles, special files, recycling or credentials.
"""
from __future__ import annotations

from functools import partial
import hashlib
import io
import tarfile

import win32con as wc

from creation_controls import read_prefs, seed
from workbench import Access, ROOT, Window, archive, launch, main, require, same_tree, until

PROJECTION = "预计位置  "
SMART = "智能创建同名目录"
STOP = "同名文件 停止并提示"
REPLACE = "核对后替换，仅限本次"
WARNING = "有目录、文件类型或父级路径冲突，请更换输出位置。"
FIND = "搜索名称或路径"


def profile_for(root):
    require(root.name.startswith("qing-native-") and root.resolve() == root
            and root.is_relative_to((ROOT / "evidence").resolve()) and not any(root.iterdir()),
            "Expected an empty private worktree evidence fixture")
    profile = root / "profile"
    seed(profile, sameFolder=True, overwrite="error", reduceMotion=True,
         deepExtract=False, openAfter=False, closeAfter=False, status=True)
    return profile


def put(path, data):
    with path.open("xb") as f:
        f.write(data)


def stamp(path):
    meta = path.stat()
    return [meta.st_ino, meta.st_mtime_ns, hashlib.sha256(path.read_bytes()).hexdigest()]


def compound(layout, exe, root, out, result):
    profile = profile_for(root)
    source = root / "book.v2.tar.gz"
    cases = {
        "single": {"one.txt": b"solo"},
        "wrapped": {"Book.v2/inside.txt": b"wrapped", "Book.v2/other.txt": b"peer"},
        "mixed": {"Book.v2/inside.txt": b"inner", "root.txt": b"outside"},
    }
    members = cases[layout]
    with tarfile.open(source, "x:gz", format=tarfile.USTAR_FORMAT) as container:
        for name, data in members.items():
            item = tarfile.TarInfo(name)
            item.size, item.mtime = len(data), 1_700_000_000
            container.addfile(item, io.BytesIO(data))
    original = stamp(source)
    output = root / ("Book.v2" if layout == "wrapped" else "book.v2")
    expected = {name.removeprefix("Book.v2/") if layout == "wrapped" else name: data
                for name, data in members.items()}
    with launch(exe, [source], profile, out, result) as w:
        w.wait_for(source.name, Access.TAB)
        if layout == "single":
            w.button("one.txt", Access.ENTRY)
            w.button("解压选中", Access.BUTTON)
            w.wait_for("解压范围 已选 1 项")
            w.wait_for(PROJECTION + str(output / "one.txt"))
            w.shot("01-selected")
            w.button("解压范围 已选 1 项")
            w.button("整个压缩包", Access.MENU)
        else:
            w.button("解压到", Access.BUTTON)
        w.wait_for(PROJECTION + str(output))
        w.shot("02-whole")
        w.button(SMART)
        w.wait_for(PROJECTION + str(root))
        w.button(SMART)
        w.wait_for(PROJECTION + str(output))
        w.button("解压", Access.BUTTON)
        until(lambda: all((output / k).is_file() for k in expected), "Missing smart output", 30)
        w.wait_for("智能解压  ·  " + source.name + "  ·  已完成", Access.BUTTON)
        w.shot("03-written")
    require(sorted(p.name for p in root.iterdir()) ==
            sorted([source.name, profile.name, output.name]), "Unexpected wrapper or extra output")
    same_tree(output, expected)
    require(stamp(source) == original, "Source archive changed")
    result.update(layout=layout, source=original, actual_stem=output.name,
                  content_verified=len(expected), spelling_verified=True)


def barrier(kind, exe, root, out, result):
    profile = profile_for(root)
    source = root / "blocked.zip"
    target = root / "blocked"
    target.mkdir()
    parent = kind == "parent"
    member = "reports/entry.txt" if parent else "reports.txt"
    issue = "父级被文件阻挡" if parent else "类型不符"
    existing = target / ("reports" if parent else "reports.txt")
    if parent:
        sentinel = existing
    else:
        existing.mkdir()
        sentinel = existing / "keep.txt"
    put(source, archive({member: b"proposed"}))
    put(sentinel, b"must stay")
    before = [stamp(p) for p in (source, sentinel)]

    def untouched():
        require(set(root.iterdir()) == {profile, source, target}, "Unexpected output")
        same_tree(target, {sentinel.relative_to(target).as_posix(): b"must stay"})
        require([stamp(p) for p in (source, sentinel)] == before, "Source or blocker changed")

    def review(w, name):
        w.wait_for("同名文件核对")
        w.wait_for(WARNING)
        until(lambda: any(i.name.replace("\\", "/") == issue + "  " + member
                          for i in w.ax.snapshot()), "Missing blocked archive member")
        w.wait_for("目标位置  " + str(existing))
        labels = [item.name for item in w.ax.snapshot()]
        for prefix in ("包内版本  ", "已有版本  "):
            require(any(label.startswith(prefix) and "·" in label for label in labels),
                    f"Missing conflict metadata {prefix}")
        for label in ("确认替换", "确认解压", "跳过已有文件", "为新文件改名"):
            require(label not in labels, f"Blocked conflict offered {label}")
        w.shot(name)
        untouched()
        w.key(wc.VK_ESCAPE)
        w.wait_for("查看同名文件", Access.BUTTON)

    with launch(exe, [source], profile, out, result) as w:
        w.button("解压到", Access.BUTTON)
        w.wait_for(PROJECTION + str(target))
        w.wait_for(STOP)
        w.button("查看同名文件", Access.BUTTON)
        review(w, "01-blocked")
        # Explicit ordinary stop policy. Do not submit a replacement operation.
        w.wait_for(STOP)
        w.button("解压", Access.BUTTON)
        review(w, "02-stop")
        w.button(STOP)
        w.button(REPLACE, Access.MENU)
        w.button("查看同名文件", Access.BUTTON)
        review(w, "03-preview-only")
        w.wait_for("同名文件 " + REPLACE)
        w.key(wc.VK_ESCAPE)
        w.button("解压到", Access.BUTTON)
        w.wait_for(STOP)
        w.shot("04-reopened")
        w.key(wc.VK_ESCAPE)
    untouched()
    require(read_prefs(profile)["overwrite"] == "error", "Approval leaked to settings")
    result.update(kind=kind, blockers_preserved=True, original=before,
                  review_count=3, temporary_choice_discarded=True)


def task_focus(exe, root, out, result):
    profile = profile_for(root)
    source, other = root / "run.zip", root / "find.zip"
    count = 10000 if Window.functional_delay < .1 else 20000
    members = {f"item-{n:05}.txt": f"item {n:05}\n".encode() * 8 for n in range(count)}
    put(source, archive(members))
    put(other, archive({"note-a.txt": b"a", "note-b.txt": b"b", "index.txt": b"excluded"}))
    original = [stamp(p) for p in (source, other)]
    prefix = "智能解压  ·  run.zip  ·  "
    done = prefix + "已完成"
    detail = "详情"  # One task. Only repeated actions need their archive suffix.

    def focused(items):
        return [(i.role, i.name) for i in items if i.focus] == [(Access.EDIT, FIND)]

    def rows(items):
        return sorted(i.name for i in items if i.role == Access.ENTRY)

    def active(items):
        return any(i.role == Access.BUTTON and i.name.startswith(prefix)
                   and (i.name == prefix + "进行中" or i.name.endswith("%")) for i in items)

    with launch(exe, [source, other], profile, out, result) as w:
        w.wait_for(other.name, Access.TAB)
        w.button(source.name, Access.TAB)
        w.wait_for("item-00000.txt", Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        w.wait_for(PROJECTION + str(root / "run"))
        w.functional_delay = 0
        w.button("解压", Access.BUTTON)
        w.absent("保存到")
        w.button(other.name, Access.TAB)
        w.wait_for("index.txt", Access.ENTRY)
        w.key(wc.VK_F3)
        until(lambda: focused(w.ax.snapshot()), "Expected the search editor on the second tab")
        w.input.text("note-")
        wanted = ["note-a.txt", "note-b.txt"]
        until(lambda: rows(w.ax.snapshot()) == wanted, "Initial query did not filter the list")
        initial = w.ax.snapshot()
        require(active(initial) and focused(initial) and rows(initial) == wanted,
                "No confirmed overlap of the active task and focused filtered search")
        w.shot("01-overlap", .01)
        w.ax.find(done, Access.BUTTON, timeout=120)
        after = w.ax.snapshot()
        require(focused(after) and rows(after) == wanted,
                "Background completion changed the focused editor, tab or active query")
        w.input.text("b")
        until(lambda: rows(w.ax.snapshot()) == ["note-b.txt"], "Lost the existing query or new input")
        require(focused(w.ax.snapshot()), "Search lost focus after appending the new character")
        w.shot("02-after-finish")
        w.button(done, Access.BUTTON)
        w.wait_for("查看全部", Access.BUTTON)
        w.wait_for(detail, Access.BUTTON)
        # Do not let keystrokes edit the covered page, or let Escape clear
        # its live query instead of dismissing the transient task panel.
        w.input.text("x")
        w.wait_for("查看全部", Access.BUTTON)
        w.shot("03-panel")
        w.key(wc.VK_ESCAPE)
        w.absent("查看全部")
        w.wait_for("note-b.txt", Access.ENTRY)
        until(lambda: focused(w.ax.snapshot()) and rows(w.ax.snapshot()) == ["note-b.txt"],
              "Dismissing the recent tasks panel did not restore the filtered search")
        w.key(wc.VK_BACK)
        until(lambda: rows(w.ax.snapshot()) == wanted, "Recent tasks lost the search caret")
        w.shot("03a-search-restored")

        def status_focused():
            return [(i.name, i.role) for i in w.ax.snapshot() if i.focus] == [(done, Access.BUTTON)]

        for _ in range(60):
            w.key(wc.VK_TAB)
            if status_focused():
                break
        require(status_focused(), "Keyboard could not reach the completed task")
        w.key(wc.VK_RETURN)
        w.wait_for("查看全部", Access.BUTTON)
        w.key(wc.VK_ESCAPE)
        w.absent("查看全部")
        until(status_focused, "Task button identity was lost while the panel covered the page")
        w.shot("03b-button-restored")
        w.button("任务", Access.BUTTON)
        w.wait_for(detail, Access.BUTTON)
        history = w.ax.snapshot()
        require(sum(i.name.startswith(done + "  ·  ") for i in history) == 1
                and sum(i.name == detail and i.role == Access.BUTTON for i in history) == 1,
                "Expected the only completed extraction's details")
        w.button(detail, Access.BUTTON)
        w.wait_for("复制任务详情", Access.BUTTON)
        w.wait_for("打开结果位置", Access.BUTTON)
        w.shot("04-history")
        w.key(wc.VK_ESCAPE)
        w.wait_for(detail, Access.BUTTON)
    same_tree(root / "run", members)
    require([stamp(p) for p in (source, other)] == original, "Input changed during background work")
    require(not (root / "find").exists(), "Unexpected extraction on the second tab")
    result.update(overlap=True, focus_after_finish=True, appended_query=True, verified=count,
                  search_restored=True, button_restored=True, reopened_history=True,
                  location_invoked=False, copied=False, originals=original)


CASES = {
    "compound_single": partial(compound, "single"),
    "compound_wrapped": partial(compound, "wrapped"),
    "compound_mixed": partial(compound, "mixed"),
    "blocked_parent": partial(barrier, "parent"),
    "blocked_directory": partial(barrier, "directory"),
    "task_focus": task_focus,
}


if __name__ == "__main__":
    raise SystemExit(main(CASES))
