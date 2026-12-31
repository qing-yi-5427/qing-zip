"""Repeated native preview and idle observations on ordinary generated ZIPs.

This is a resource trend, not a pass threshold for a physical GPU or display.
Job accounting covers the whole owned process tree. No global input or viewer.
"""
import time

from host import digest
from metrics import idle, job_memory
from preview import close, color_visible, frame, open_readonly, png, sample
from preview_restore import LARGE, NEW, OLD, readable, restore, suspend
from workbench import Access, launch, main, require, until


def cycles(exe, root, out, result):
    pictures = {"甲.png": OLD, "乙.png": NEW}
    source = sample(root, "预览驻留.zip", {name: png(LARGE, LARGE, shade)
                                         for name, shade in pictures.items()})
    original = digest(source)
    steps = result["steps"] = []
    intervals = result["idle"] = {}

    def stationary(label, seconds):
        row = intervals[label] = idle(w.app, seconds)
        require(row["stable_processes"], "Processes changed during " + label)

    with launch(exe, [source], root/"profile", out, result) as w:
        for name in pictures:
            w.wait_for(name, Access.ENTRY)
        time.sleep(.5)
        stationary("initial", 5)
        for i in range(12):
            name = list(pictures)[i % 2]
            shade = pictures[name]
            other = NEW if shade == OLD else OLD
            row = dict(index=i, name=name)
            steps.append(row)
            open_readonly(w, name)
            frame(w, LARGE, LARGE, shade, f"{i:02}-opened")
            require(not color_visible(w, other), "Unrelated previous image remained visible")
            row["opened"] = job_memory(w.app)
            suspend(w)
            row["suspended"] = job_memory(w.app)
            if i == 11:
                stationary("minimized", 10)
            restore(w)
            require("打开原图" in readable(w, result), "Missing restored image controls")
            frame(w, LARGE, LARGE, shade, f"{i:02}-restored")
            row["restored"] = job_memory(w.app)
            close(w, name)
            until(lambda: not color_visible(w, shade), "Dismissed image remained visible")
            row["closed"] = job_memory(w.app)
        # Separate dismissal animation and delayed texture disposal from
        # sustained idle usage after all transient work has settled.
        stationary("dismissal", 3)
        stationary("closed", 15)
        stationary("settled", 30)
        w.shot("12-after-idle")
        require(not any(color_visible(w, shade) for shade in pictures.values()),
                "Old image resurfaced while idle")
    require(digest(source) == original, "Preview changed the ZIP")
    result.update(original=original, rounds=len(steps), image_size=[LARGE, LARGE])


if __name__ == "__main__":
    raise SystemExit(main({"cycles": cycles}))
