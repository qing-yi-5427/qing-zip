"""A delayed inner ZIP must respect a later row or tab choice.

Only two generated ordinary archives, an isolated private HWND and its local
profile. No external editor, embedded executable, Shell integration, clipboard,
writeback, missing input or changes to an original. Use a new --out directory.
"""
from functools import partial
import hashlib
from io import BytesIO
import json
import time
import zipfile

import win32con as wc
import win32gui
from browser import hashes, title, zip_file
from workbench import Access, ROOT, hosted_scratch, launch, main, require, same_archive, until
from workbench_list_focus import inspect_selection

A = "parent.zip"
B = "another.zip"
INNER = "inside.zip"
PARENT_ROW = "parent-note.txt"
PEER_ROW = "peer-note.txt"
PEER_OTHER = "untouched.txt"
LEAF = "data-00000.txt"
FIRST = sorted([A, B])
ALL = sorted([A, B, INNER])


def child_bytes(count):
    data = BytesIO()
    with zipfile.ZipFile(data, "w", zipfile.ZIP_STORED, allowZip64=True) as z:
        for i in range(count):
            z.writestr(f"data-{i:05}.txt", b"plain member")
    return data.getvalue()


def state(w):
    entries = w.ax.snapshot()
    w.app.check(w.hwnd)
    return dict(tabs=sorted(i.name for i in entries if i.role == Access.TAB),
                title=win32gui.GetWindowText(w.hwnd),
                focus=[i.name for i in entries if i.focus],
                visible=[i.name for i in entries if i.role == Access.ENTRY][:4])


def confirm_inner(w):
    title(w, INNER)
    w.wait_for(LEAF, Access.ENTRY)
    current = state(w)
    require(current["tabs"] == ALL and LEAF in current["visible"],
            f"Expected one usable inner tab {current}")
    return current


def request(w, mode, result):
    # Resolve both targets in the confirmed parent view. Posting Enter and
    # the next click consecutively permits a deterministic choice before the
    # listing arrives. Dispatch times do not measure end-to-end latency.
    if mode != "direct":
        name, role = (B, Access.TAB) if mode == "switched" else (PARENT_ROW, Access.ENTRY)
        x, y = w.ax.point(name, role)
    initial = result["initial"] = state(w)
    require(initial["tabs"] == FIRST and initial["focus"] == [INNER]
            and initial["title"] == f"{A} — qing-zip" and PARENT_ROW in initial["visible"],
            "The nested-open request did not start on the parent member")
    started = w.input.key(wc.VK_RETURN)
    w.record["actions"].append(["vk", wc.VK_RETURN])
    if mode != "direct":
        posted = w.input.click(x, y)
        w.record["actions"].append([name, x, y])
        result["dispatch_gap_ms"] = round((posted - started) * 1000, 3)

    expected = B if mode == "switched" else A
    marker = PEER_ROW if mode == "switched" else PARENT_ROW
    # A tab-strip click retains keyboard focus there while the selected
    # item remains visible in the list. Row presses focus the item itself.
    focused = B if mode == "switched" else marker

    def arrived():
        observed = state(w)
        if observed["tabs"] == ALL:
            result["arrival"] = observed
            return True
        if (mode != "direct" and "intervening_choice" not in result
                and observed["tabs"] == FIRST and observed["focus"] == [focused]
                and marker in observed["visible"]
                and observed["title"] == f"{expected} — qing-zip"):
            result["intervening_choice"] = observed
        return False

    until(arrived, "The nested archive never appeared", 45)
    w.shot("02-arrival", max(.4, w.functional_delay))
    after = result["after_arrival"] = state(w)
    require(after["tabs"] == ALL, "A tab was duplicated, replaced or dropped")
    if mode == "direct":
        result["direct"] = confirm_inner(w)
        return

    result["preserved"] = (after["title"] == f"{expected} — qing-zip"
                           and marker in after["visible"] and after["focus"] == [focused])
    # Obtain independent evidence even in a red run. A corrective click is
    # recorded separately and cannot turn lost focus into a passing result.
    if not result["preserved"]:
        w.button(expected, Access.TAB)
        title(w, expected)
    w.wait_for(marker, Access.ENTRY)
    other = PEER_OTHER if mode == "switched" else INNER
    selected = result["selected"] = inspect_selection(w, [marker, other])
    require(selected == {marker: True, other: False}, "Original row choice was lost")
    w.shot("03-selection")
    w.button(INNER, Access.TAB)
    result["explicit_tab"] = confirm_inner(w)
    w.shot("04-explicit-tab")


def exercise(mode, exe, root, out, result):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve() == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Expected an empty independent G: evidence TEMP")
    count = result["member_count"] = 3 if mode == "direct" else 100_000
    payload = child_bytes(count)
    result["child_sha256"] = hashlib.sha256(payload).hexdigest()
    contents = {INNER: payload, PARENT_ROW: b"parent row"}
    peer_contents = {PEER_ROW: b"independent choice", PEER_OTHER: b"not selected"}
    parent = zip_file(root, A, contents)
    peer = zip_file(root, B, peer_contents)
    sources = [peer, parent]
    before = result["originals"] = hashes(sources)
    profile = root / "profile"
    try:
        with launch(exe, sources, profile, out, result) as w:
            until(lambda: state(w)["tabs"] == FIRST, "Missing one of the two input tabs")
            if mode == "switched":
                w.button(B, Access.TAB)
                title(w, B)
                w.button(PEER_ROW, Access.ENTRY)
                require(inspect_selection(w, peer_contents) == {PEER_ROW: True, PEER_OTHER: False},
                        "Failed to prepare the peer selection")
            w.button(A, Access.TAB)
            title(w, A)
            w.button(INNER, Access.ENTRY)
            w.shot("01-before")
            request(w, mode, result)

            # A fresh user-initiated open of the same parent/member must
            # activate the existing tab once, with the same identified rows.
            w.button(A, Access.TAB)
            title(w, A)
            w.button(INNER, Access.ENTRY)
            w.submit()
            result["explicit_reopen"] = confirm_inner(w)
            w.shot("05-reused")
            require(state(w)["tabs"] == ALL, "An explicit retry opened duplicate tabs")
    finally:
        result["after"] = hashes(sources)
        require(result["after"] == before, "A parent changed while browsing")
    same_archive(parent, contents)
    same_archive(peer, peer_contents)
    settings = profile / "local/qing-zip/native/settings-v1.json"
    recents = json.loads(settings.read_text(encoding="utf8"))["preferences"]["recent"]
    require(len(recents) == 2 and set(recents) == set(map(str, sources)),
            "A temporary path reached recent archives")
    if mode != "direct":
        require("intervening_choice" in result,
                "The other selection was not observed before the inner tab appeared")
        require(result["preserved"], "A late inner ZIP took focus from a later user choice")


if __name__ == "__main__":
    raise SystemExit(main({name: partial(exercise, name)
                           for name in ("direct", "switched", "selected")}))
