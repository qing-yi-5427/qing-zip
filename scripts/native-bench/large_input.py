"""Bound the first exact UIA result for short search bursts on 100,000 ZIP members.

Private desktop only. Mouse messages target this run's owned window. Text uses
plain WM_CHAR after the owned search field has focus. No global input or IME.
"""
from __future__ import annotations

from functools import partial
import hashlib
from pathlib import Path
import time

import win32con as wc
import win32gui

from browser import hashes, only, view
from metrics import distribution
from pair_probe import observe, verify_event
from workbench import Access, launch, main, require, until
from workbench_large_list import CLEAR, COUNT, FIND, build, confirmed_search, nested, unchanged

CASES = ("flatten", "sort", "refine")
SAMPLES = 20
LIMIT = 8
PREFIX = "照片-"
FLAT = "平铺子目录"
HEADING = "按名称排序"
FOLDERS = ["A/", "A/Batch-01/", "B/", "B/Batch-02/"]


def target(i):
    # Five queries per folder and sort direction. Never reuse an old exact hit.
    half = COUNT // 2
    return (5789 + i * 8597) % half + (i // 2 % 2) * half


def snapshot(items):
    rows = sorted((item.rect[1], item.name) for item in items if item.role == Access.ENTRY)
    files = [name for _, name in rows if not name.endswith("/")]
    return dict(count=len(rows), files=files[:3],
                folders=sorted(name for _, name in rows if name.endswith("/")),
                editor=[(item.role, item.name) for item in items if item.focus]
                == [(Access.EDIT, FIND)],
                clear=any(item.name == CLEAR and item.role == Access.BUTTON for item in items))


def exact(state, member):
    return state["count"] == 1 and state["files"] == [member]


def ordered(state, descending=False):
    order = range(COUNT - 1, COUNT - 4, -1) if descending else range(3)
    return state["files"] == [nested(i) for i in order]


def flat(state, descending=False):
    return not state["clear"] and state["folders"] == FOLDERS and ordered(state, descending)


def root_only(state):
    return not state["clear"] and state["folders"] == ["A/", "B/"] and state["count"] == 2


def ready(state, refine):
    if refine:
        return state["editor"] and state["clear"] and ordered(state) and not state["folders"]
    return state["editor"] and not state["clear"]


def initial_view(state, kind, descending):
    if kind == "refine":
        return "prefix"
    if flat(state, descending):
        return "updated"
    previous = root_only(state) if kind == "flatten" else flat(state, not descending)
    return "previous" if previous else "intermediate"


def post(w, text):
    # Caller obtained the complete, focused UIA snapshot immediately beforehand.
    require(text and all(c in "照片-0123456789" for c in text), "Unexpected input")
    w.app.check(w.hwnd)
    first = time.perf_counter()
    last = len(text) - 1
    for i, char in enumerate(text):
        if i == last:
            before = time.perf_counter()
        win32gui.PostMessage(w.hwnd, wc.WM_CHAR, ord(char), 1)
    after = time.perf_counter()
    w.record["actions"].append(["WM_CHAR", text])
    return first, (before - first) * 1000, (after - first) * 1000


def setup(w, kind):
    if kind == "refine":
        w.button(FIND, Access.EDIT)
        confirmed_search(w)
        sent, _, _ = post(w, PREFIX)
    else:
        if kind == "flatten":
            w.button("列表和视图设置", Access.BUTTON)
            label = FLAT
            point = w.ax.point(FLAT, Access.MENU)
            sent = w.input.click(*point)
            # The popup can still own pointer hits until the next frame.
            # Route Find through the verified private window, not global input.
            w.input.key(wc.VK_F3)
            w.record["actions"].append(["click-and-find", label, point, wc.VK_F3])
        else:
            field = w.ax.point(FIND, Access.EDIT)
            point = w.ax.point(HEADING, Access.BUTTON)
            sent = w.input.click(*point)
            w.input.click(*field)
            w.record["actions"].append(["click-and-focus", HEADING, point, field])
    return observe(w, sent, kind, snapshot, lambda s: ready(s, kind == "refine"), LIMIT)


def reset(w, kind, descending, row):
    w.button(CLEAR, Access.BUTTON)
    if kind != "refine":
        until(lambda: flat(snapshot(w.ax.snapshot()), descending),
              "Clearing search lost the requested flat listing or sort direction")
        if kind == "flatten":
            row["flat_after_clear"] = snapshot(w.ax.snapshot())
            view(w, FLAT)
    if kind != "sort":
        until(lambda: root_only(snapshot(w.ax.snapshot())), "Root view was not restored")
    return snapshot(w.ax.snapshot())


def trial(w, kind, i, row):
    member = nested(target(i))
    descending = kind == "sort" and i % 2 == 0
    text = ("" if kind == "refine" else PREFIX) + f"{target(i):05d}"
    row.update(index=i, member=member, text=text, descending=descending)
    row["setup"] = setup(w, kind)
    sent, before, after = post(w, text)
    row.update(last_begin_ms=before, last_end_ms=after)
    event = row["input"] = observe(w, sent, text, snapshot, lambda s: exact(s, member), LIMIT)
    # The last character was enqueued somewhere inside its PostMessage call.
    # Crossing reads cannot tighten the lower bound to the end of a miss.
    row["lower_ms"] = max(0, event["after_ms"] - after)
    row["upper_ms"] = event["observed_ms"] - before
    if i in (0, SAMPLES - 1):
        w.shot(f"{i + 1:02d}-exact")
    else:
        time.sleep(.04)
    state = row["confirmed"] = snapshot(w.ax.snapshot())
    require(exact(state, member) and state["editor"] and state["clear"],
            f"Exact hit was not stable: {state}")
    row["reset"] = reset(w, kind, descending, row)


def summarize(kind, samples, lifetime_ms):
    """Recompute all reported bounds from raw reads. Also usable on archived JSON."""
    require(kind in CASES and len(samples) == SAMPLES, "Incomplete trial set")
    previous = 0
    views = {}
    for i, row in enumerate(samples):
        member = nested(target(i))
        descending = kind == "sort" and i % 2 == 0
        text = ("" if kind == "refine" else PREFIX) + f"{target(i):05d}"
        require(row["index"] == i and row["member"] == member and row["text"] == text
                and row["descending"] is descending, "Wrong target, query or order")
        pre = row["setup"]
        start = verify_event(pre, kind, lambda s: ready(s, kind == "refine"),
                             previous, lifetime_ms, LIMIT)
        state = pre["readings"][-1][2]
        require(not exact(state, member), "Expected hit existed before input")
        label = initial_view(state, kind, descending)
        views[label] = views.get(label, 0) + 1
        event = row["input"]
        previous = verify_event(event, text, lambda s: exact(s, member),
                                start, lifetime_ms, LIMIT)
        begin, end = row["last_begin_ms"], row["last_end_ms"]
        require(0 <= begin <= end <= event["readings"][0][0] and
                row["lower_ms"] == max(0, event["after_ms"] - end) and
                row["upper_ms"] == event["observed_ms"] - begin and
                0 <= row["lower_ms"] <= row["upper_ms"], "Invalid final-character bracket")
        check = row["confirmed"]
        require(exact(check, member) and check["editor"] and check["clear"], "Unstable hit")
        if kind == "flatten":
            require(flat(row["flat_after_clear"]), "Flat view did not survive the search")
        require(flat(row["reset"], descending) if kind == "sort" else root_only(row["reset"]),
                "Wrong listing after reset")

    def stats(fn):
        return distribution(fn(row) for row in samples)

    return dict(view_at_focus=views,
                final_lower_ms=stats(lambda r: r["lower_ms"]),
                final_upper_ms=stats(lambda r: r["upper_ms"]),
                bracket_width_ms=stats(lambda r: r["upper_ms"] - r["lower_ms"]),
                burst_lower_ms=stats(lambda r: r["input"]["after_ms"]),
                burst_upper_ms=stats(lambda r: r["input"]["observed_ms"]),
                setup_ms=stats(lambda r: r["setup"]["observed_ms"]),
                trigger_to_hit_ms=stats(lambda r: r["input"]["sent_ms"] -
                                        r["setup"]["sent_ms"] + r["input"]["observed_ms"]),
                probes=stats(lambda r: r["input"]["probes"]),
                hit_probe_ms=stats(lambda r: r["input"]["probe_ms"]))


def run(kind, exe, root, out, result):
    source = build(root, "层级.zip", nested)
    before = hashes([source])
    samples = result["samples"] = []
    result["script_sha256"] = hashlib.sha256(Path(__file__).read_bytes()).hexdigest()
    with launch(exe, [source], root/"profile", out, result) as w:
        only(w, "A/", "B/")
        if kind == "sort":
            view(w, FLAT)
            until(lambda: flat(snapshot(w.ax.snapshot())), "No flat ascending view")
        for i in range(SAMPLES):
            row = {}
            samples.append(row)
            trial(w, kind, i, row)
        w.shot("restored")
    unchanged(source, before, result)
    result["statistics"] = summarize(kind, samples, w.record["lifetime_ms"])


if __name__ == "__main__":
    raise SystemExit(main({kind: partial(run, kind) for kind in CASES}))
