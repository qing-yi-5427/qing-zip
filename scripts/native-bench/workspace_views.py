"""Observe bounded UIA fragments of the private archive window, no hooks."""
import win32con as wc

from browser import TREE_ITEM, title
from browser_scale import characters, tree_info
from host import require
from pair_probe import observe, verify_event
from workbench import Access, until
from workspace_fixtures import FOLDERS, SEARCH, SMALL, SMALL_FILES, TREE


KEYS = (("last_child", wc.VK_END), ("parent", wc.VK_LEFT), ("fold_parent", wc.VK_LEFT),
        ("home", wc.VK_HOME), ("fold_root", wc.VK_LEFT), ("expand_root", wc.VK_RIGHT))
SWITCHES = (TREE, SEARCH, SMALL, SEARCH, TREE, SMALL)
RESULT = "照片-67890.txt"
FIRST = "A00000/"
LAST_A = f"A{FOLDERS-1:05}"
LAST_B = f"B{FOLDERS-1:05}"
ROOT_TEXT = "第 1 级，同级第 1 项，共 1 项，已展开"


def view(items):
    def cells(role):
        return sorted(([i.name, list(i.rect)] for i in items if i.role == role),
                      key=lambda pair: (pair[1][1], pair[1][0]))
    return dict(tree=cells(TREE_ITEM), entries=cells(Access.ENTRY),
                tabs=sorted(i.name for i in items if i.role == Access.TAB),
                focus=[[i.role, i.name] for i in items if i.focus],
                filtered=any(i.name == "清除搜索" for i in items))


def names(rows):
    return [r[0] for r in rows]


def valid_tree(state, step):
    listing = names(state["entries"])
    rows = names(state["tree"])
    if (not 3 <= len(listing) < 100 or not 1 <= len(rows) < 100 or
            listing != [f"A{i:05}/" for i in range(len(listing))] or state["filtered"]):
        return False
    first = rows[:3] == [TREE, "A00000", "B00000"]
    return {
        "origin": first, "last_child": rows[-1:] == [LAST_B],
        "parent": LAST_A in rows and LAST_B in rows, "fold_parent": rows[-1:] == [LAST_A],
        "home": first, "fold_root": rows == [TREE], "expand_root": first,
    }[step]


def tree_match(state, origin, step):
    target = {"parent": LAST_A, "last_child": LAST_B, "fold_parent": LAST_A}.get(step, TREE)
    return (state["tabs"] == sorted([TREE, SMALL]) and state["focus"] == [[TREE_ITEM, target]] and
            state["entries"] == origin["entries"] and valid_tree(state, step) and
            (step != "expand_root" or state["tree"] == origin["tree"]))


def open_tree(w):
    w.ax.find(SMALL, Access.TAB, timeout=48)
    w.button(TREE, Access.TAB)
    title(w, TREE)
    w.ax.find(FIRST, Access.ENTRY, timeout=48)
    w.button(TREE, TREE_ITEM)
    w.wait_for("B00000", TREE_ITEM)
    tree_info(w, TREE, 1, ROOT_TEXT)


class Directory:
    inputs = (TREE, SMALL)
    steps = [k for k, _ in KEYS]
    frames = ["01-root.png", "02-restored.png"]

    @staticmethod
    def ready(w, row):
        open_tree(w)
        initial = row["origin"] = view(w.ax.snapshot())
        require(tree_match(initial, initial, "origin"), "Unexpected initial tree viewport")
        w.shot("01-root")

    @staticmethod
    def exercise(w, row):
        for step, key in KEYS:
            event = observe(w, w.input.key(key), [step, key], view,
                            lambda s: tree_match(s, row["origin"], step), 10)
            row["steps"].append(event)

    @staticmethod
    def complete(w, row):
        tree_info(w, TREE, 1, ROOT_TEXT)
        w.shot("02-restored")

    @staticmethod
    def verify(row, run, start, end):
        initial = row["origin"]
        require(tree_match(initial, initial, "origin") and
                run["tree_metadata"] == [dict(name=TREE, position=1, description=ROOT_TEXT, focus=True)]*2
                and [s["focused"] for s in run["captures"]] == [[TREE], [TREE]],
                "Tree focus or root metadata changed")
        for (step, key), event in zip(KEYS, row["steps"], strict=True):
            start = verify_event(event, [step, key], lambda s: tree_match(s, initial, step),
                                 start, end, 10)


def tab_match(state, name):
    if state["tabs"] != sorted([TREE, SEARCH, SMALL]) or state["focus"] != [[Access.TAB, name]]:
        return False
    if name == TREE:
        return valid_tree(state, "fold_parent")
    expected = [RESULT] if name == SEARCH else SMALL_FILES
    return names(state["entries"]) == expected and state["filtered"] is (name == SEARCH)


class Tabs:
    inputs = (TREE, SEARCH, SMALL)
    steps = ["small_tree", "tree_query", "query_small", "small_query", "query_tree", "tree_small"]
    frames = ["01-tree.png", "02-query.png", "03-small.png", "04-restored.png"]

    @staticmethod
    def ready(w, row):
        open_tree(w)
        w.key(wc.VK_END)
        w.wait_for(LAST_B, TREE_ITEM)
        w.key(wc.VK_LEFT)
        w.key(wc.VK_LEFT)
        tree_info(w, LAST_A, FOLDERS, f"第 2 级，同级第 {FOLDERS} 项，共 {FOLDERS} 项，已折叠")
        w.button(SEARCH, Access.TAB)
        w.ax.find("照片-00000.txt", Access.ENTRY, timeout=48)
        w.button("搜索名称或路径", Access.EDIT)
        characters(w, RESULT.removesuffix(".txt"))
        w.wait_for(RESULT, Access.ENTRY)
        # Calibrate all three saved states before timing any round trip.
        views = row["views"] = {}
        for name, frame in zip(Tabs.inputs, Tabs.frames):
            w.button(name, Access.TAB)
            title(w, name)
            until(lambda: tab_match(view(w.ax.snapshot()), name), "Missing initial tab state " + name)
            w.shot(frame[:-4])
            views[name] = view(w.ax.snapshot())
            require(tab_match(views[name], name), "Unstable prepared tab")
        row["points"] = {name: w.ax.point(name, Access.TAB) for name in Tabs.inputs}

    @staticmethod
    def exercise(w, row):
        for index, name in enumerate(SWITCHES):
            sent = w.input.click(*row["points"][name])
            event = observe(w, sent, [index, name], view, lambda s: s == row["views"][name], 10)
            row["steps"].append(event)

    @staticmethod
    def complete(w, row):
        title(w, SMALL)
        w.shot("04-restored")

    @staticmethod
    def verify(row, run, start, end):
        from pair_audit import point

        require(set(row["views"]) == set(row["points"]) == set(Tabs.inputs) and
                [s["focused"] for s in run["captures"]] == [[n] for n in (*Tabs.inputs, SMALL)],
                "Missing tab references or incorrect focus")
        for name in Tabs.inputs:
            require(tab_match(row["views"][name], name), "Missing or stale tab reference")
            point(run["window"], row["points"][name])
        for index, (name, event) in enumerate(zip(SWITCHES, row["steps"], strict=True)):
            start = verify_event(event, [index, name], lambda s: s == row["views"][name], start, end, 10)
