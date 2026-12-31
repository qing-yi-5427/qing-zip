"""Compare private x64 native Releases, without writing extraction or preview output.

Use the same ordinary 100k-entry archive and disposable profiles. Events stop
at a complete UIA match. These timings do not measure presentation, physical
key latency or photo decoding. An odd, one-pair run is diagnostic only.
"""
from pathlib import Path

import win32con as wc

from host import digest, require
from native_pair import PREFERENCES, measurements, pairs
import pair_audit
from pair_probe import verify_event, verify_job
from pair_run import main
import preview_album as album
import workbench_projection as projection


MODULES = ("dialog_pairs", "browser", "browser_scale", "creation_reader", "workbench_output",
           "preview", "preview_grid", "preview_album", "workbench_projection")


class Dialog:
    def __init__(self, module, scope):
        self.module, self.scope = module, scope

    def controls(self):
        return dict(rows=self.module.COUNT, archive=self.module.ARCHIVE_SHA256,
                    chunks=list(getattr(self.module, "EDITS", ())), cpu_scope=self.scope)

    def prepare(self, root):
        return [self.module.large_archive(root)]

    @staticmethod
    def identity(inputs):
        sample, = inputs
        return digest(sample)

    def measure(self, w, inputs, row):
        sample, = inputs
        siblings = set(sample.parent.iterdir())
        self.module.measure(w, sample, row)
        require(siblings == set(sample.parent.iterdir()), "Preview published a file")

    @staticmethod
    def finish(inputs, row):
        sample, = inputs
        require(not sample.with_suffix("").exists() and
                not (sample.parent / "delivery-01-new").exists(), "Unexpected dialog output")


TESTS = {
    "projection": Dialog(projection, "editor ready through 300 ms after the edit sequence"),
    "album": Dialog(album, "chooser command through 240 ms of stable Job membership"),
}


def summary(report):
    measured = pairs(report)[1:]
    metrics = {
        "open_observed_ms": lambda r: r["open"]["observed_ms"],
        "open_bracket_ms": lambda r: r["open"]["observed_ms"] - r["open"]["after_ms"],
        "final_open_probe_ms": lambda r: r["open"]["probe_ms"],
        "job_cpu_ms": lambda r: r["jobCpuMs"],
        "job_window_ms": lambda r: r["jobEndMs"] - r["jobStartMs"],
        "private_ws_before": lambda r: r["privateBefore"],
        "private_ws_after": lambda r: r["privateAfter"],
        "private_ws_delta": lambda r: r["privateAfter"] - r["privateBefore"],
    }
    if report["test"] == "projection":
        metrics["sequence_ms"] = lambda r: r["sequence_ms"]
    result = {name: measurements(measured, get) for name, get in metrics.items()}
    if report["test"] == "projection":
        result["edits"] = [
            dict(index=i, chunk=chunk,
                 observed_ms=measurements(measured, lambda r: r["edits"][i]["observed_ms"]),
                 final_probe_ms=measurements(measured, lambda r: r["edits"][i]["probe_ms"]))
            for i, chunk in enumerate(projection.EDITS)
        ]
    return result


def verify_projection(row, run):
    opening = row["open"]
    verify_event(opening, "解压到", lambda names: names == ["交付"], 0, row["jobStartMs"], 22)
    start, end = row["sequenceStartMs"], row["sequenceEndMs"]
    edits = row["edits"]
    require(row["jobStartMs"] <= start < end <= row["jobEndMs"] - 299 and
            end - start == row["sequence_ms"] and len(edits) == len(projection.EDITS),
            "Incomplete projection sequence or missing post-edit tail")
    path = ""
    for index, (event, chunk) in enumerate(zip(edits, projection.EDITS)):
        path += chunk
        require(event["characters"] == len(chunk), "Unexpected projection chunk")
        wanted = str(Path(path[1:]) / "交付")
        start = verify_event(event, [index, chunk], lambda names: names == [wanted], start, end, 22)
    require([s["focused"] for s in run["captures"]] == [["保存到"], [projection.SMART]],
            "Projection focus changed")
    actions = run["actions"]
    require(len(actions) == 4 and actions[0] == ["vk", wc.VK_END] and
            actions[-1] == ["vk", wc.VK_ESCAPE] and
            all(a[0] == projection.SMART for a in actions[1:3]), "Missing smart restoration")
    for action in actions[1:3]:
        pair_audit.point(run["window"], action[1:])
    return ["01-edited.png", "02-restored.png"]


def verify_album(row, run):
    opening = row["open"]
    verify_event(opening, "图片预览…", album.matches, row["jobStartMs"], row["jobEndMs"] - 239, 20)
    require(not row.get("edits") and opening["visible"] == len(opening["readings"][-1][2]["names"])
            and album.matches(row["tail"], tail=True) and
            [s["focused"] for s in run["captures"]] == [[album.FIRST], [album.LAST]],
            "Unexpected picture list or focus")
    actions = run["actions"]
    require(len(actions) == 2 and actions[0][0] == "压缩包更多操作" and
            actions[1] == ["vk", wc.VK_END], "Wrong album commands")
    pair_audit.point(run["window"], actions[0][1:])
    return ["01-chooser.png", "02-end.png"]


def validate(report, row, run):
    verify_job(row, run)
    pair_audit.point(run["window"], row["point"])
    return verify_projection(row, run) if report["test"] == "projection" else verify_album(row, run)


def audit(folder, report, pins=None):
    require(report["complete"] is True and "error" not in report, "Incomplete receipt")
    scenario = TESTS[report["test"]]
    require(report["preferences"] == PREFERENCES and all(
            report[k] == v for k, v in scenario.controls().items()), "Unexpected scenario or seed")
    pair_audit.audit(folder, report, MODULES, validate, pins)
    require(report["summary"] == summary(report), "Statistics differ from raw observations")


if __name__ == "__main__":
    main(__doc__, TESTS, MODULES, summary, audit)
