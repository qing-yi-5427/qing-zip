"""Offline tests for private workbench observations, no launched GUI."""
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import zipfile

from test_dialog_pairs import trial
from workspace_fixtures import SHA, SMALL_FILES, generate, identity
from workspace_pairs import gpu_coverage, summary
from workspace_parallel import JOBS, matches, payload, verify_files, verify_workers
from unittest.mock import patch
from workspace_views import (Access, Directory, KEYS, LAST_A, LAST_B, RESULT, ROOT_TEXT,
                             SEARCH, SMALL, SWITCHES, TREE, TREE_ITEM, Tabs)


def cells(names):
    return [[name, [0, i*4, 8, i*4+3]] for i, name in enumerate(names)]


def tree(rows, focus):
    return dict(entries=cells(["A00000/", "A00001/", "A00002/"]), tree=cells(rows),
                focus=[[TREE_ITEM, focus]], tabs=sorted([TREE, SMALL]), filtered=False)


def reading(index, command, state):
    return dict(command=command, sent_ms=110+index*10, after_ms=0,
                observed_ms=3, probe_ms=2, probes=1, readings=[[1, 3, deepcopy(state)]])


def directory():
    origin = tree([TREE, "A00000", "B00000"], TREE)
    end = [LAST_A, LAST_B]
    states = [tree(end, LAST_B), tree(end, LAST_A), tree([LAST_A], LAST_A), origin,
              tree([TREE], TREE), origin]
    steps = [reading(i, list(command), state) for i, (command, state) in enumerate(zip(KEYS, states))]
    run = dict(tree_metadata=[dict(name=TREE, position=1, description=ROOT_TEXT, focus=True)]*2,
               captures=[dict(focused=[TREE])]*2)
    return dict(origin=origin, steps=steps), run


def tabs():
    views = {name: tree([LAST_A], LAST_A) for name in Tabs.inputs}
    for name in Tabs.inputs:
        views[name].update(tabs=sorted(Tabs.inputs), focus=[[Access.TAB, name]])
    views[SEARCH].update(entries=cells([RESULT]), filtered=True)
    views[SMALL].update(entries=cells(SMALL_FILES))
    row = dict(points={name: [5+i, 3] for i, name in enumerate(Tabs.inputs)}, views=views,
               steps=[reading(i, [i, name], views[name]) for i, name in enumerate(SWITCHES)])
    run = dict(window=trial("album")["runs"][0]["window"],
               captures=[dict(focused=[n]) for n in (*Tabs.inputs, SMALL)])
    return row, run


class WorkspacePairs(unittest.TestCase):
    def test_ordinary_fixture(self):
        with TemporaryDirectory() as tmp:
            small = generate(Path(tmp), SMALL)
            self.assertEqual(identity([small]), {SMALL: SHA[SMALL]})
            with zipfile.ZipFile(small) as archive:
                self.assertEqual(archive.namelist(), SMALL_FILES)
                self.assertIsNone(archive.testzip())
            with self.assertRaises(RuntimeError):
                generate(Path(tmp), "unexpected.zip")

    def test_tree_rejects_mixed_views_and_false_folds(self):
        row, run = directory()
        Directory.verify(row, run, 100, 200)
        for stage, mutation in ((0, lambda s: s.update(focus=[[TREE_ITEM, LAST_A]])),
                                (1, lambda s: s["entries"].reverse()),
                                (2, lambda s: s.update(tree=cells([LAST_A, LAST_B]))),
                                (4, lambda s: s.update(tree=cells([TREE, "A00000"]))),
                                (5, lambda s: s["tree"][0][1].__setitem__(0, 3))):
            damaged = deepcopy(row)
            mutation(damaged["steps"][stage]["readings"][0][2])
            with self.assertRaises(RuntimeError):
                Directory.verify(damaged, run, 100, 200)

    def test_tab_rejects_lost_filter_scroll_and_order(self):
        row, run = tabs()
        Tabs.verify(row, run, 100, 200)
        for mutate in (lambda d: d["views"][SEARCH].update(filtered=False),
                       lambda d: d["views"][TREE].update(tree=cells([TREE])),
                       lambda d: d["steps"][1]["readings"][0][2].update(focus=[]),
                       lambda d: d["steps"][4]["readings"][0][2]["tree"][0][1].__setitem__(1, 0.1),
                       lambda d: d["steps"].reverse()):
            damaged = deepcopy(row)
            mutate(damaged)
            with self.assertRaises(RuntimeError):
                Tabs.verify(damaged, run, 100, 200)

    def test_each_worker_must_be_owned_stable_and_progressing(self):
        original = [dict(pid=i, created=i*1000, image="qzip-worker.exe") for i in (7,8)]
        memory = dict(member_count=3, members=[dict(pid=4, created=4000, image="qing-zip.exe"),
                                                *original])
        load = dict(before=memory, after=memory, stable_processes=True, start_ms=30, end_ms=120)
        initial = dict(elapsed_ms=32, members=[dict(m, writes=8, bytes=100) for m in original])
        final = dict(elapsed_ms=110, members=[dict(m, writes=9, bytes=125) for m in original])
        verify_workers(load, initial, final, 4, {"qzip-worker.exe"})
        for bad in (dict(writes=8), dict(bytes=90), dict(pid=7), dict(created=333),
                    dict(image="unknown.exe")):
            sample = deepcopy(final)
            sample["members"][1].update(bad)
            with self.assertRaises(RuntimeError):
                verify_workers(load, initial, sample, 4, {"qzip-worker.exe"})

    def test_dual_activity_and_order_are_required_in_the_same_read(self):
        state = dict(busy=1, focused=False, filtered=False,
                     names=["照片-99999.txt","照片-99998.txt","照片-99997.txt"])
        self.assertTrue(matches(state, 0))
        self.assertFalse(matches(dict(state, busy=0), 0))
        self.assertFalse(matches(state, 1))
        self.assertTrue(matches(dict(state, focused=True), 1))
        self.assertTrue(matches(dict(state, filtered=True, names=[RESULT]), 2))
        self.assertFalse(matches(dict(state, filtered=True, names=[RESULT,RESULT]), 2))

    def test_every_published_byte_and_no_extra_outputs(self):
        counts = {name: 2 for name in JOBS}
        with TemporaryDirectory() as tmp, patch.dict(JOBS, counts):
            files = []
            for name in [*counts, SEARCH]:
                archive = Path(tmp)/name
                archive.write_bytes(b"fixture")
                files.append(archive)
                if name == SEARCH:
                    continue
                folder = archive.with_suffix("")
                folder.mkdir()
                for i in range(counts[name]):
                    target = folder / f"{archive.stem}-{i:05}.txt"
                    target.write_bytes(payload(archive.stem, i))
            self.assertEqual(verify_files(files), counts)
            target.write_bytes(b"truncated")
            with self.assertRaisesRegex(RuntimeError, "content"):
                verify_files(files)
            (Path(tmp)/"extra.txt").touch()
            with self.assertRaisesRegex(RuntimeError, "Unexpected"):
                verify_files(files)

    def test_missing_gpu_members_are_not_zero_filled(self):
        row, _ = directory()
        load = dict(seconds=.09, cpu_seconds=.04, core_percent=44,
                    before=dict(members=[dict(pid=9)], private_ws_bytes=11),
                    after=dict(private_ws_bytes=22),
                    gpu=dict(counters={"pid_9_engine": .1}, by_engine={"engine": .1},
                             max_engine_percent=.1))
        row.update(resources=load, runs=[dict(peak_job_commit=25)])
        trials = [dict(row, round=i, role=role) for i, role in
                  [(0, "candidate"), (0, "baseline"), (1, "baseline"), (1, "candidate")]]
        report = dict(rounds=1, trials=trials, actions=Directory.steps)
        self.assertTrue(gpu_coverage(load))
        self.assertIn("busiest_engine_percent", summary(report))
        load["before"]["members"].append(dict(pid=8))
        self.assertFalse(gpu_coverage(load))
        self.assertNotIn("busiest_engine_percent", summary(report))
        load["gpu"] = dict(unavailable="No PID counters")
        self.assertNotIn("busiest_engine_percent", summary(report))


if __name__ == "__main__":
    unittest.main()
