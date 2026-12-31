"""Synthetic idle receipts and API stand-ins. No app launch, OS sampling or desktop creation."""
from __future__ import annotations

import contextlib
import io
from copy import deepcopy
from datetime import datetime, timedelta, timezone
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from host import digest
import idle_audit as audit
import idle_pair as driver
import idle_signals as signals
from native_pair import save


DESKTOP = "QzBench" + "a"*32
STAMP = datetime(2026, 12, 30, tzinfo=timezone.utc)
DISPLAY = dict(Flags=1, hz=160, physical=[3840, 2160], rotation=0, Device="primary")
TRUSTED = ["--candidate", "dist/ab-workbench-11/qing-zip-0.20.0-portable/qing-zip.exe",
           "--pin", "a"*64, "--run", "idle-local"]


def at(second):
    return (STAMP+timedelta(seconds=second)).isoformat()


def trace():
    def job(i):
        return dict(TotalProcesses=1, ActiveProcesses=1, TotalUserTime=i*312500,
                    TotalKernelTime=i*156250)
    def cpu(i, scale):
        return dict(created=1234, kernel=i*156250, user=i*156250*scale, cycles=i*500*scale)
    points = [dict(start_ms=11000.01+1000*i, end_ms=11000.08+1000*i, job=job(i),
                   window_thread=cpu(i, 1), root=cpu(i, 2)) for i in range(31)]
    return dict(pid=42, thread_id=68, end_thread_id=68, end_owner_pid=42, points=points,
                idle=dict(stable_processes=True, seconds=30.001, start_ms=11000, end_ms=41001,
                          initial=job(0), final=job(30), core_percent=4.6873,
                          before=dict(member_count=1, members=[dict(pid=42, created=1234,
                                                                   image="qing-zip.exe")]),
                          after=dict(private_bytes=9, private_ws_bytes=7, ws_bytes=11)),
                peak_job_commit=13)


def flush(values):
    return dict(desktop=DESKTOP, waits_ms=values, hresults=[0]*len(values),
                start_ms=100, end_ms=4100)


class Commands(unittest.TestCase):
    def test_check_never_launches_even_with_run_name(self):
        with patch.object(driver, "bindings", return_value={"packages":{"candidate_commit":"test"}}), \
                patch.object(driver, "measure") as start, patch.object(driver, "prepare") as prep, \
                contextlib.redirect_stdout(io.StringIO()):
            driver.main(TRUSTED)
            start.assert_not_called()
            prep.assert_not_called()

    def test_only_explicit_bound_measurement_allowed(self):
        with patch.object(driver, "measure") as start, patch.object(driver, "plan_for") as load, \
                contextlib.redirect_stderr(io.StringIO()):
            for extra in (["--measure"], ["--meas", "--plan-sha256", "a"*64],
                          ["--measure", "--plan-sha256", "1", "--rounds", "1"],
                          ["--measure", "--plan-sha256", "1", "--run", "../outside"],
                          ["--audit", "--plan-sha256", "a"*64]):
                with self.assertRaises(SystemExit):
                    driver.main(TRUSTED + extra)
            load.assert_not_called()
            start.assert_not_called()
            driver.main(TRUSTED + ["--measure", "--plan-sha256", "b"*64])
            start.assert_called_once()

    def test_untrusted_inputs_and_incomplete_observers(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            path = folder/"plan.json"
            record = {"prepared_utc":at(1)}
            sha = save(path, record)
            self.assertEqual(driver.read_bound(path, sha), record)
            with self.assertRaises(RuntimeError):
                driver.read_bound(path, "5"*64)
            for log, header in ((driver.COMPILER_LOG, "utc action name pid started_utc"),
                                (driver.SESSION_LOG, "utc action flag")):
                (folder/log).write_text(header+"\n"+at(2)+" begin\n", encoding="utf8")
            with patch.object(driver, "now", return_value=at(5)):
                driver.running_logs(folder, record)
            with (folder/driver.SESSION_LOG).open("a", encoding="utf8") as out:
                out.write(at(3)+" end 0\n")
            with self.assertRaises(RuntimeError):
                driver.running_logs(folder, record)

    def test_refuse_unrelated_trees_before_loading(self):
        exe = driver.ROOT/"dist/ab-workbench-11/qing-zip-0.20.0-portable/qing-zip.exe"
        self.assertEqual(driver.trusted_exe(exe), exe)
        for path in (exe.with_name("qzip.exe"), exe.with_name("obz.exe"), driver.ROOT/"release/qing-zip.exe",
                     driver.ROOT/"dist/ab-workbench-11/old/qing-zip.exe"):
            with self.assertRaises(RuntimeError):
                driver.trusted_exe(path)

    def test_schedule(self):
        items = list(audit.schedule(["home","large"],2))
        self.assertEqual([r["build"] for r in items], ["baseline","candidate","candidate","baseline"]*2)
        self.assertEqual(len({r["name"] for r in items}),8)
        for cases, n in ((["home","home"],2), (["quick"],2), ([],2), (["large"],3), (["large"],0)):
            with self.assertRaises(RuntimeError):
                list(audit.schedule(cases,n))


class Signals(unittest.TestCase):
    def test_proxy_classification(self):
        for value, label in ((250,"250ms-like"), (6.25,"refresh-like"), (16.7,"refresh-like"),
                             (.2,"early-return"), (90,"mixed")):
            self.assertEqual(audit.flush_mode(flush([0]+[value]*8),DESKTOP), label)
        self.assertEqual(audit.flush_mode(flush([1]+[6,250]*4), DESKTOP), "mixed")
        failure = flush([6]*9)
        failure["hresults"][1] = -1
        self.assertEqual(audit.flush_mode(failure, DESKTOP), "clock-unavailable")
        for values in ([250]*8, [float("nan")]*9, [1000]*9, [-1]*9):
            with self.assertRaises(RuntimeError):
                audit.flush_mode(flush(values), DESKTOP)
        with self.assertRaises(RuntimeError):
            audit.flush_mode(flush([6]*9), "Default")

    def test_no_default_desktop_or_calling_thread_association(self):
        with patch.object(signals, "desktop_name", return_value="Default"), \
                patch.object(signals, "api") as call:
            with self.assertRaises(RuntimeError):
                signals.check_desktop(7, "Default")
            with self.assertRaises(RuntimeError):
                signals.check_desktop(7, DESKTOP)
            with self.assertRaises(RuntimeError):
                signals.isolated_flush(7, DESKTOP)
            call.assert_not_called()

    def test_incorrect_thread_rejected(self):
        fake = SimpleNamespace(pid=42, process=123, check=lambda hwnd:None, pids=lambda:[42])
        with patch.object(signals.win32process, "GetWindowThreadProcessId", return_value=[111,43]), \
                patch.object(signals, "identity") as call:
            with self.assertRaises(RuntimeError), signals.window_thread(fake, 5):
                self.fail("Foreign thread allowed")
            call.assert_not_called()

    def test_same_private_desktop_and_dedicated_worker(self):
        import threading
        seen = []
        def probe(handle, name):
            seen.append((handle, name, threading.current_thread() is threading.main_thread()))
            return [(6.25,0)]*9
        app = SimpleNamespace(desktop=78, check=lambda hwnd:None, start=0)
        with patch.object(signals, "desktop_name", return_value=DESKTOP), \
                patch.object(signals, "isolated_flush", side_effect=probe):
            signals.proxy(app, 1, {"desktop":DESKTOP})
        self.assertEqual(seen, [(78,DESKTOP,False)])

    def test_time_and_cycle_units_without_reading_real_handles(self):
        def fake(lib, name, restype, *args):
            def populate(handle, *outputs):
                self.assertEqual(handle, 123)
                values = [111, 92, 150, 270] if name == "GetThreadTimes" else [10**10]
                for out, value in zip(outputs, values, strict=True):
                    out._obj.value = value
                return 1
            return populate

        with patch.object(signals, "api", side_effect=fake):
            self.assertEqual(signals.cpu(123, "Thread"),
                             dict(created=111, kernel=150, user=270, cycles=10**10))

    def test_counters_and_clocks(self):
        values = audit.timeline(trace())
        self.assertEqual(values["root_cycles"],30000)
        self.assertEqual(values["window_thread_cycles"],15000)
        self.assertAlmostEqual(values["window_thread_core_percent"],3.125)
        self.assertAlmostEqual(values["root_core_percent"],4.6875)
        self.assertEqual(values["job_user_ms"],937.5)

    def test_incomplete_and_unstable_data_rejected(self):
        for change in (lambda a:a["points"].pop(), lambda a:a["idle"].update(seconds=25),
                       lambda a:a["points"][5].update(start_ms=15999, end_ms=16999),
                       lambda a:a.update(end_thread_id=4),
                       lambda a:a.update(end_owner_pid=52),
                       lambda a:a["points"][7]["root"].update(created=456),
                       lambda a:a["points"][-1]["window_thread"].update(kernel=1000000000),
                       lambda a:a["points"][8]["job"].update(TotalProcesses=7),
                       lambda a:a["points"][19]["window_thread"].update(cycles=0),
                       lambda a:a["points"][21]["root"].update(kernel=-1)):
            row = trace()
            change(row)
            with self.assertRaises(RuntimeError):
                audit.timeline(row)

    def test_windows_and_captures_fail_closed(self):
        view = dict(client=[0,0,1650,1200], window_class="Zed::Window", monitor="primary",
                    hz=160, dpi=144)
        audit.window(view, "candidate", "primary")
        for field, value in (("client",[0,0,990,1200]),("monitor","elsewhere"),("dpi",96),
                             ("window_class","Tauri Window"),("hz",60)):
            with self.assertRaises(RuntimeError):
                audit.window({**view, field:value}, "candidate", "primary")


class Audit(unittest.TestCase):
    def test_complete_trial_and_switching_during_settle(self):
        row = trace()
        win = dict(client=[0,0,1650,1200], window_class="Zed::Window", monitor="primary",
                   hz=160, dpi=144)
        row.update(case="home", phase="fresh", build="candidate", name="home-01-candidate",
                   archive_sha256=None, archive_after=None, window=win, after_window=win, exit=0,
                   webview_instrumented=False, children_after_grace=[], desktop=DESKTOP,
                   capture_sha256="a"*64, after_sha256="b"*64, observations=[[300,20,0]],
                   matched_ms=300, previous_unmatched_ms=None, hwnd_ms=220, resize_ms=245,
                   final_capture_ms=41201, lifetime_ms=41300, tree_cleanup_ms=41302,
                   pre=dict(flush([6.25]*9), start_ms=400, end_ms=500),
                   post=dict(flush([6.25]*9), start_ms=41002, end_ms=41102))
        idle = row["idle"]
        row["accounting"] = idle["final"]
        member = idle["before"]["members"][0]
        member.update(idle["after"])
        idle["before"] = dict(idle["after"], members=[member], elapsed_ms=10999, member_count=1)
        idle["after"] = dict(idle["before"], elapsed_ms=41002)
        idle["gpu"] = {"unavailable":"mock"}
        idle["cpu_seconds"] = 1.40625
        idle["core_percent"] = 100*idle["cpu_seconds"]/idle["seconds"]
        with patch.object(audit,"template"), patch.object(audit,"validate_capture"), \
                patch.object(audit,"pixels"), patch.object(audit,"validate_observation"), \
                patch.object(audit.benchmark,"signal_crop"):
            self.assertEqual(audit.review_row(Path("."), row, "primary")["modes"],
                             ["refresh-like","refresh-like"])
            for altered in (dict(pre=dict(row["pre"],end_ms=2000)),
                            dict(post=dict(row["post"],start_ms=41000)),
                            dict(forced_cleanup=True), dict(after_sha256=""),
                            dict(archive_after="bad")):
                with self.assertRaises(RuntimeError):
                    audit.review_row(Path("."), {**row, **altered}, "primary")

    def test_analyze_with_offline_samples(self):
        plan = dict(cases=["home"], rounds=2, prepared_utc=at(0),
                    host=dict(session_flag=0, platform=dict(displays=[DISPLAY])))
        steps = list(audit.schedule(["home"],2))
        for i, step in enumerate(steps):
            step.update(started_utc=at(i*50+4), ended_utc=at(i*50+49), tree_cleanup_ms=44000,
                        desktop="QzBench"+f"{i:032x}", compilers_at_start=[], compilers_after=[],
                        idle=dict(concurrent_compilers=[]))
        session = [(STAMP+timedelta(seconds=i),0)for i in range(203)]
        compiler = (session[1][0], session[-1][0], [])
        mode = ["refresh-like","refresh-like"]
        def reviewed(folder, row, monitor):
            return dict(role=row["build"], signals=dict(core=1 if row["build"]=="baseline" else 2),
                        modes=mode, stable=True, gpu_max_engine_percent=0)

        with tempfile.TemporaryDirectory() as directory, patch.object(audit, "review_row", reviewed):
            folder = Path(directory)
            save(folder/"plan.json", plan)
            report=dict(started=at(3), ended=at(200), complete=True, trials=steps,
                        plan_sha256=digest(folder/"plan.json"))
            def run(observers=compiler, watch=session):
                return audit.analyze(plan,report,folder,observers,watch)
            self.assertTrue(run()["strict_eligible"])
            self.assertEqual(run()["cases"]["home"]["paired"]["core"]["deltas"],[1,1])
            self.assertFalse(run(watch=session[::3])["strict_eligible"])
            self.assertFalse(run(watch=[*session[:-5],(session[-4][0],1),*session[-3:]])["strict_eligible"])
            dirty=(*compiler[:2],[(session[7][0],session[9][0],"rustc",123)])
            self.assertFalse(run(observers=dirty)["strict_eligible"])
            mode[0]="250ms-like"
            self.assertIsNone(run()["cases"]["home"]["paired"])
            old = deepcopy(steps[3])
            steps[3]["desktop"]=steps[0]["desktop"]
            with self.assertRaises(RuntimeError):
                run()
            steps[3] = old
            steps.reverse()
            with self.assertRaises(RuntimeError):
                run()


if __name__ == "__main__":
    unittest.main()
