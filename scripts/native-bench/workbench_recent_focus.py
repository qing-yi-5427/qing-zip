"""Navigate same-name archives by keyboard in a disposable native profile.

Only local ordinary ZIPs are opened. Never invoke a system context menu.
"""
import win32con as wc

from host import digest
from workbench import Access, archive, launch, main, require
from workbench_intake_limits import history, tabs


def focus_item(w, name):
    w.wait_for(name, Access.BUTTON)
    for step in range(36):
        if any(i.role == Access.BUTTON and i.name == name and i.focus for i in w.ax.snapshot()):
            return step
        w.key(wc.VK_TAB)
    raise AssertionError("Recent item did not participate in keyboard navigation")


def same_name(exe, root, out, result):
    profile = root / "profile"
    folder = root / "已收文档" / ("同一项目长目录" * 7)
    files = {}
    for i, (team, member) in enumerate((("上海", "周二.txt"), ("北京", "周三.txt")), 1):
        source = folder / team / "会议纪要.zip"
        source.parent.mkdir(parents=True)
        source.write_bytes(archive({member: team.encode()}))
        files[source] = digest(source)
        with launch(exe, [source], profile, out, result) as w:
            w.wait_for(member, Access.ENTRY)
            w.shot(f"0{i}-list")

    left, right = [f"{p.name}  ·  {p.parent}" for p in files]
    steps = []
    with launch(exe, [], profile, out, result) as w:
        w.wait_for(right, Access.BUTTON)
        steps.append(focus_item(w, left))
        w.shot("03-home")
        w.submit()
        w.wait_for("周二.txt", Access.ENTRY)
        w.absent("周三.txt")
        w.shot("04-first")
        w.button("最近打开", Access.BUTTON)
        w.wait_for("清空记录")
        w.wait_for(left, Access.BUTTON)
        steps.append(focus_item(w, right))
        w.shot("05-recent")
        w.key(wc.VK_SPACE)
        w.wait_for("周三.txt", Access.ENTRY)
        w.absent("周二.txt")
        w.shot("06-second")

    # The last archive opened is now first. Remove the second row by its
    # exact button name, then check both the saved path and the surviving ZIP.
    removed, kept = files
    history(profile, [kept, removed])
    remove = "从记录中移除  ·  "
    with launch(exe, [], profile, out, result) as w:
        w.button("最近打开", Access.BUTTON)
        w.wait_for("清空记录", Access.BUTTON)
        w.wait_for(remove + right, Access.BUTTON)
        removal_steps = focus_item(w, remove + left)
        w.shot("07-remove-second")
        w.submit()
        w.wait_for(kept.name, Access.BUTTON)
        w.wait_for(remove + kept.name, Access.BUTTON)
        w.absent(remove + left)
        w.absent(remove + right)
        tabs(w, [])
        w.shot("08-remaining")
    history(profile, [kept])

    with launch(exe, [], profile, out, result) as w:
        w.wait_for(kept.name, Access.BUTTON)
        w.button(kept.name, Access.BUTTON)
        w.wait_for("周三.txt", Access.ENTRY)
        w.absent("周二.txt")
        w.shot("09-after-restart")
    history(profile, [kept])
    result.update(remove_keyboard_steps=removal_steps, second_removed=True, survivor_reopened=True)
    require(all(digest(p) == expected for p, expected in files.items()), "A source archive changed")
    result.update(keyboard_steps=steps, names_disambiguated=True, originals_preserved=True)


if __name__ == "__main__":
    raise SystemExit(main({"same_name": same_name}))
