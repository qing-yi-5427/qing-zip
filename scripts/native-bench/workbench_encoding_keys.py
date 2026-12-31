"""Preview the exact selected legacy-name member without a paint barrier.

Use disposable, generated ZIPs. Post only to the owned private window.
The input intervals describe this driver, not application latency.
"""
from __future__ import annotations

import hashlib
import time

import win32con as wc

from browser import only
from workbench import Access, launch, main, require, until
from workbench_encoding_extract import choose
from workbench_encodings import CASES, sample
from workbench_focus import focus
from workbench_list_focus import inspect_selection


def preview(exe, root, out, result, *, count):
    codec, label, stem = CASES["japanese"]
    path = root/"japanese.zip"
    names, markers, original = sample(path, codec, stem, count)
    with launch(exe, [path], root/"profile", out, result) as w:
        choose(w, label, names)
        observations = result["attempts"] = []
        # Use distinct points on repeated presses so Windows doesn't open
        # a text file as a double click. No global keyboard state changes.
        for index, gap in enumerate([0, 90, 0, 16, 0, 32, 0, 90, 0, 6, 0, 90]):
            member = index % count
            name = names[member]
            x, y = w.ax.point(name, Access.ENTRY)
            x += 14 if index % 2 else -14
            start = w.input.click(x, y)
            if gap:
                time.sleep(gap / 1000)
            delta = (w.input.key(wc.VK_SPACE) - start) * 1000
            w.record["actions"].append(["select-space", name, x, y, gap, round(delta, 3)])
            row = dict(name=name, requested_ms=gap, posted_ms=round(delta, 3))
            observations.append(row)
            expected = {candidate: candidate == name for candidate in names}
            try:
                w.wait_for(markers[member], 50020)
                w.wait_for("复制文本", Access.BUTTON)
                require(not any(n.name in markers and n.name != markers[member]
                                for n in w.ax.snapshot()), "Another member's content is visible")
            except Exception:
                row["focus"] = focus(w)
                row["selection"] = inspect_selection(w, expected)
                raise
            if index in (0, 11):
                w.shot(f"{index + 2:02d}-preview")
            w.key(wc.VK_ESCAPE)
            only(w, *names)
            until(lambda: focus(w) == [name] and inspect_selection(w, expected) == expected,
                  "Preview did not return to its original selection")
            row["returned"] = True
    require(hashlib.sha256(path.read_bytes()).hexdigest() == original, "Source ZIP changed")
    result.update(original=original, names=names)


def single(exe, root, out, result):
    preview(exe, root, out, result, count=1)


def alternating(exe, root, out, result):
    preview(exe, root, out, result, count=4)


if __name__ == "__main__":
    raise SystemExit(main({"single": single, "alternating": alternating}))
