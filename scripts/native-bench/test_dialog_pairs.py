"""Offline receipt tests with synthetic clocks, tiny patterns and no processes."""
from contextlib import nullcontext, redirect_stdout
from copy import deepcopy
from io import StringIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from PIL import Image
import win32con as wc

import dialog_pairs as d
from host import SCRIPTS, digest
from native_access import Access
import native_pair as p
import pair_run
from pair_audit import session
from pair_probe import verify_event, verify_job


def stamp(second):
    return f"2026-12-29T01:00:{second:02d}+00:00"


def builds(folder):
    records = {}
    payload = (SCRIPTS / "native-payload.txt").read_text(encoding="utf8").splitlines()
    for role, letter in zip(p.ROLES, "ab"):
        commit = letter * 40
        files = {k: (letter if k in p.IMAGES else "f") * 64 for k in payload}
        binary = {k: v for k, v in files.items() if k.startswith("runtime/") or k in p.IMAGES}
        proof = dict(target=p.TARGET, rustflags=["flags"], schema=2,
                     images={k: files[k] for k in p.IMAGES})
        record = dict(dirty=False, reused_existing_binaries=False, start_commit=commit,
                      end_commit=commit, started_utc=stamp(0), completed_utc=stamp(1),
                      target=p.TARGET, rustflags=proof["rustflags"], provenance=proof, files=files)
        sha = p.save(folder / (role+"-build.json"), record)
        records[role] = dict(commit=commit, build_json_sha256=sha,
                             sha256=binary[p.IMAGES[0]], package=binary)
    return records


def event(command, sent, state):
    return dict(command=command, sent_ms=sent, observed_ms=5, probes=2, probe_ms=1,
                after_ms=1, readings=[[1, 2, None], [4, 5, state]])


def scenario(test):
    if test == "album":
        def state(first):
            names = [f"相片-{i:05}.png" for i in range(first, first+5)]
            return dict(notes=1, names=names, focused=[names[-1 if first else 0]])
        opening = event("图片预览…", 111, state(0))
        opening["readings"][0][2] = dict(notes=0, names=[], focused=[])
        opening["visible"] = 5
        return (dict(open=opening, tail=state(99995)),
                [["压缩包更多操作", 5, 5], ["vk", wc.VK_END]],
                [("01-chooser.png", d.album.FIRST), ("02-end.png", d.album.LAST)])
    path = ""
    edits = []
    for i, text in enumerate(d.projection.EDITS):
        path += text
        step = event([i, text], 120 + 10*i, [path[1:] + "\\交付"])
        edits.append(dict(characters=len(text), **step))
    return (dict(open=event("解压到", 20, ["交付"]), edits=edits,
                 sequenceStartMs=116, sequenceEndMs=240, sequence_ms=124),
            [["vk", wc.VK_END], [d.projection.SMART, 7, 8],
             [d.projection.SMART, 7, 8], ["vk", wc.VK_ESCAPE]],
            [("01-edited.png", "保存到"), ("02-restored.png", d.projection.SMART)])


def trial(test, ordinal=1):
    extra, actions, images = scenario(test)
    created = int(p.instant(stamp(ordinal)).timestamp() * 10_000_000) + 116444736000000000
    member = dict(pid=77, created=created, image="qing-zip.exe")
    sizes = dict(private_bytes=500, private_ws_bytes=100, ws_bytes=230)
    memory = dict(members=[dict(member, **sizes)], member_count=1, **sizes)
    first = dict(TotalProcesses=2, ActiveProcesses=1, TotalKernelTime=5000, TotalUserTime=1000)
    last = dict(first, TotalKernelTime=10000, TotalUserTime=6000)
    window = dict(dpi=96, hz=120, monitor="desk", window_class="Zed::Window",
                  client=[0, 0, 25, 25], rect=[2, 3, 34, 35])
    run = dict(window=window, desktop="QzBench"+f"{ordinal:032x}", pid=77, exit=0,
               children_after_grace=[], webview_instrumented=False, actions=actions,
               accounting=dict(last, ActiveProcesses=0), peak_job_commit=600,
               lifetime_ms=725, tree_cleanup_ms=726,
               captures=[dict(image=file, focused=[label], controls=9, client=window["client"])
                         for file, label in images])
    return dict(started_utc=stamp(ordinal), ended_utc=stamp(ordinal+1), runs=[run], status="passed",
                compilersBefore=[], compilersAfter=[], endWindow=deepcopy(window), point=[7, 5],
                memoryBefore=dict(memory, elapsed_ms=100), memoryAfter=dict(memory, elapsed_ms=580),
                privateBefore=100, privateAfter=100, jobStartMs=110, jobEndMs=550, process_starts=0,
                jobCpuMs=1, jobBefore=first, jobAfter=last, preferences=p.PREFERENCES, **extra)


def sample(folder, test):
    device = dict(os="win", python="3", cpu="cpu", logical_cores=4, graphics="gpu",
                  displays=[dict(Device="desk", hz=120)])
    data = dict(start_utc=stamp(0), rounds=2, test=test, preferences=p.PREFERENCES,
                scripts=p.sources(d.MODULES), platform=device, builds=builds(folder),
                **d.TESTS[test].controls())
    data.update(plan_sha256=p.save(folder / "plan.json", data), trials=[], complete=True)
    for i, (index, role) in enumerate(p.plan(2), 1):
        row = dict(trial(test, i), round=index, role=role, archive=data["archive"],
                   sha256=data["builds"][role]["sha256"])
        case = folder / f"{index:03}-{role}"
        case.mkdir()
        for shot in row["runs"][0]["captures"]:
            path = case / shot["image"]
            pattern = Image.new("RGB", (32, 32), "#0c1622")
            pattern.paste("#efd801", (4, 4, 28, 28))
            pattern.save(path)
            shot["sha256"] = digest(path)
        row["case_sha256"] = p.save(case / "case.json", dict(plan=data["plan_sha256"], trial=row))
        data["trials"].append(row)
    return dict(data, summary=d.summary(data), end_utc=stamp(9))


class DialogPairs(unittest.TestCase):
    def test_win32_rect_round_trip(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp)/"sample.json"
            data = dict(client=(0, 0, 640, 480))
            sha = p.save(path, data)
            p.check_json(path, data, sha)
            p.check_json(path, json.loads(path.read_bytes()), sha)

    def test_complete_and_retained_artifacts(self):
        for test in d.TESTS:
            with self.subTest(test=test), TemporaryDirectory() as tmp:
                folder = Path(tmp)
                report = sample(folder, test)
                pins = [b["build_json_sha256"] for b in report["builds"].values()]
                d.audit(folder, report, pins)
                with self.assertRaisesRegex(RuntimeError, "packaging"):
                    d.audit(folder, report, pins[::-1])
                copy = deepcopy(report)
                copy["trials"][1]["jobCpuMs"] = 11
                copy["summary"] = d.summary(copy)
                with self.assertRaisesRegex(RuntimeError, "Checkpoint"):
                    d.audit(folder, copy)
                copy = deepcopy(report)
                copy["scripts"]["native-bench/inputs.py"] = "0"*64
                with self.assertRaisesRegex(RuntimeError, "source"):
                    d.audit(folder, copy)
                with next(folder.rglob("*.png")).open("ab") as out:
                    out.write(b"altered")
                with self.assertRaisesRegex(RuntimeError, "screenshot"):
                    d.audit(folder, report)

    def test_failed_trial_is_checkpointed_and_not_a_complete_pair(self):
        def fail(*_args):
            raise RuntimeError("missing expected path")

        stub = SimpleNamespace(controls=lambda: dict(archive="1"*64),
                               prepare=lambda root: [], identity=lambda _: "1"*64, measure=fail)
        with (TemporaryDirectory() as tmp, patch.object(pair_run, "platform_info", return_value={}),
              patch.object(pair_run, "bind", side_effect=lambda _, folder: builds(folder)),
              patch.object(pair_run, "launch", return_value=nullcontext(None))):
            folder = Path(tmp) / "failure"
            with self.assertRaisesRegex(RuntimeError, "expected path"):
                pair_run.execute(folder, dict.fromkeys(p.ROLES, None), "projection", 2, stub,
                                 d.MODULES, d.summary, d.audit)
            report = json.loads((folder / "projection-pairs.json").read_bytes())
            self.assertFalse(report["complete"])
            first, = report["trials"]
            self.assertEqual(first["status"], "failed")
            self.assertEqual(first["case_sha256"], digest(folder / "000-candidate/case.json"))
            with self.assertRaisesRegex(RuntimeError, "Incomplete receipt"):
                d.audit(folder, report)

    def test_merged_runtime_not_accepted(self):
        with TemporaryDirectory() as tmp:
            folder = Path(tmp)
            report = builds(folder)
            p.packages(folder, report)
            report["candidate"]["package"]["runtime/7zip/7z.dll"] = "e"*64
            with self.assertRaisesRegex(RuntimeError, "Runtime"):
                p.packages(folder, report)

    def test_event_intervals_and_first_hit(self):
        original = event("click", 8, "ok")
        for mutate in (lambda e: e.update(after_ms=5), lambda e: e.update(probes=1),
                       lambda e: e.update(probe_ms=6), lambda e: e.update(sent_ms=18),
                       lambda e: e["readings"][0].__setitem__(2, "ok"),
                       lambda e: e["readings"][1].__setitem__(0, 1)):
            data = deepcopy(original)
            mutate(data)
            with self.assertRaises(RuntimeError):
                verify_event(data, "click", lambda value: value == "ok", 5, 21, 1)

    def test_equal_sized_chunks_are_not_interchangeable(self):
        for mutate in (lambda r: r["edits"].reverse(),
                       lambda r: r["edits"].__setitem__(slice(1,-1), r["edits"][1:-1][::-1]),
                       lambda r: r["edits"][2]["readings"][1].__setitem__(2, ["stale"]),
                       lambda r: r.update(sequenceEndMs=260, sequence_ms=144)):
            row = trial("projection")
            mutate(row)
            with self.assertRaises(RuntimeError):
                d.verify_projection(row, row["runs"][0])

    def test_ordered_focused_chooser(self):
        rows = [SimpleNamespace(name=f"相片-{i:05}.png", role=Access.ENTRY, focus=i == 0,
                                rect=(10, 10*i, 20, 10*i+9)) for i in range(5)]
        result = d.album.chooser([*reversed(rows), SimpleNamespace(name=d.album.NOTE, role=0)])
        self.assertTrue(d.album.matches(result))
        result["names"][3] = result["names"][1]
        self.assertFalse(d.album.matches(result))
        row = trial("album")
        row["tail"]["focused"] = []
        with self.assertRaises(RuntimeError):
            d.verify_album(row, row["runs"][0])

    def test_counter_rollback_churn_and_memory_mismatch(self):
        for mutate in (lambda r: r["jobAfter"].update(TotalKernelTime=4000, TotalUserTime=12000),
                       lambda r: r["jobAfter"].update(ActiveProcesses=4),
                       lambda r: r.update(process_starts=123), lambda r: r.update(privateBefore=9),
                       lambda r: r["runs"][0].update(lifetime_ms=.001),
                       lambda r: r["memoryBefore"]["members"][0].update(created=3000)):
            row = trial("album")
            mutate(row)
            with self.assertRaises(RuntimeError):
                verify_job(row, row["runs"][0])

    def test_private_desktop_and_display(self):
        device = dict(displays=[dict(Device="desk", hz=120)])
        for mutate in (lambda run: run.update(pid=-1), lambda run: run.update(desktop="Default"),
                       lambda run: run.update(forced_cleanup=True),
                       lambda run: run["window"].update(hz=90)):
            row = trial("projection")
            mutate(row["runs"][0])
            with self.assertRaises(RuntimeError):
                session(row, set(), device)

    def test_pair_deltas_order_and_calibration(self):
        rows = [dict(round=i, role=role, value=(i*10 + (i if role == "candidate" else 0)) or 900)
                for i, role in p.plan(2)]
        result = p.measurements(p.pairs(dict(rounds=2, trials=rows))[1:], lambda row: row["value"])
        self.assertEqual(result["deltas"], [1, 2])
        self.assertEqual(result["baseline"]["maximum"], 20)
        self.assertEqual(result["difference_by_first"]["candidate"]["median"], 2)
        with self.assertRaises(RuntimeError):
            list(p.plan(3))

    def test_strict_requires_external_coverage_including_calibration(self):
        with TemporaryDirectory() as tmp, redirect_stdout(StringIO()):
            folder = Path(tmp)
            data = sample(folder, "album")
            log = folder / "observer.txt"
            log.write_text(f"utc action name pid started_utc\n{stamp(0)} begin\n{stamp(9)} end\n")
            p.compiler_report(data, log, True)
            with self.assertRaises(RuntimeError):
                p.compiler_report(data, None, True)
            data["trials"][0]["compilersBefore"] = ["cargo.exe"]
            with self.assertRaises(RuntimeError):
                p.compiler_report(data, log, True)


if __name__ == "__main__":
    unittest.main()
