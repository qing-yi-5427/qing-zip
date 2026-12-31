"""Paired native Release measurements on private Win32 desktops.

Only send window-local messages. UIA results are bounds on observable control
state, not frame times. Job memory and GPU snapshots surround the whole action
sequence, with screenshots and fixture setup outside the measured interval.
"""
from host import require
from metrics import competing_compilers, process_interval, validate_tree
from native_pair import PREFERENCES, measurements, pairs
import pair_audit
from pair_run import main
from preview_grid import settled
from workspace_fixtures import SHA, generate, identity
from workspace_views import Directory, Tabs
from workspace_parallel import Parallel, verify_files
from workbench import until


MODULES = ("workspace_pairs", "workspace_views", "workspace_fixtures", "workspace_parallel",
           "browser", "browser_scale", "preview_grid", "preview")


class Workspace:
    members = 1

    def __init__(self, scene):
        self.scene = scene

    def controls(self):
        return dict(archive={name: SHA[name] for name in self.scene.inputs},
                    inputs=list(self.scene.inputs), actions=self.scene.steps)

    def prepare(self, root):
        return [generate(root, name) for name in self.scene.inputs]

    identity = staticmethod(identity)

    def measure(self, w, inputs, row):
        root = inputs[0].parent
        original = set(root.iterdir())
        self.scene.ready(w, row)
        settled(w.app)
        self.record(w, row)
        self.scene.complete(w, row)
        require(original == set(root.iterdir()), "Browser created an unexpected output")

    def record(self, w, row):
        row["compilersBefore"] = competing_compilers()
        row["steps"] = []
        with process_interval(w.app) as resources:
            self.scene.exercise(w, row)
        row["resources"] = resources
        row["compilersAfter"] = sorted(set(competing_compilers() + resources["concurrent_compilers"]))

    @staticmethod
    def finish(_inputs, _row):
        pass


class UnderLoad(Workspace):
    members = 3
    stage = staticmethod(Parallel.stage)

    def measure(self, w, inputs, row):
        self.scene.ready(w, row)
        settled(w.app)
        try:
            self.scene.submit(w, inputs, row)
            self.record(w, row)
            self.scene.complete(w, row)
        except Exception:
            # An early worker exit invalidates the trial. Allow the other
            # ordinary extraction to drain before propagating the failure.
            until(lambda: w.app.pids() == [w.app.pid] and not any(
                "项任务运行中" in item.name for item in w.ax.snapshot()),
                "Active jobs did not drain", timeout=90)
            raise

    @staticmethod
    def finish(inputs, row):
        row["verified"] = verify_files(inputs)


TESTS = {"tree": Workspace(Directory), "tabs": Workspace(Tabs), "parallel": UnderLoad(Parallel)}


def gpu_coverage(load):
    if "unavailable" in load["gpu"]:
        return False
    observed = {int(k.split("_", 2)[1]) for k in load["gpu"]["counters"]}
    return observed == {m["pid"] for m in load["before"]["members"]}


def duration(row):
    first, *_, last = row["steps"]
    return last["sent_ms"] + last["observed_ms"] - first["sent_ms"]


def summary(report):
    measured = pairs(report)[1:]
    stats = {
        "sequence_ms": duration,
        "job_window_ms": lambda r: r["resources"]["seconds"] * 1000,
        "job_cpu_ms": lambda r: r["resources"]["cpu_seconds"] * 1000,
        "one_core_percent": lambda r: r["resources"]["core_percent"],
        "private_ws_before": lambda r: r["resources"]["before"]["private_ws_bytes"],
        "private_ws_after": lambda r: r["resources"]["after"]["private_ws_bytes"],
        "peak_commit_entire_run": lambda r: r["runs"][0]["peak_job_commit"],
    }
    sampled = [r["resources"] for pair in measured for r in pair]
    covered = sum(gpu_coverage(load) for load in sampled)
    if (len(sampled) == covered and
            len({tuple(sorted(r["gpu"]["by_engine"])) for r in sampled}) == 1):
        stats["busiest_engine_percent"] = lambda r: r["resources"]["gpu"]["max_engine_percent"]
    result = {key: measurements(measured, get) for key, get in stats.items()}
    result["gpu_all_member_samples"] = covered
    result["steps"] = {
        name: dict(observed_ms=measurements(measured, lambda r: r["steps"][i]["observed_ms"]),
                   bracket_ms=measurements(measured, lambda r:
                       r["steps"][i]["observed_ms"] - r["steps"][i]["after_ms"]),
                   final_probe_ms=measurements(measured, lambda r: r["steps"][i]["probe_ms"]))
        for i, name in enumerate(report["actions"])}
    return result


def validate(report, row, run):
    scenario = TESTS[report["test"]]
    scene = scenario.scene
    load = row["resources"]
    # Neither native role may have WebView2. The shared validator uses the
    # literal 'baseline' exclusively for the previous Tauri application's tree.
    validate_tree(dict(run, build="native", interaction_load=load), "interaction_load")
    require(load["stable_processes"] and
            set(load["concurrent_compilers"]).issubset(row["compilersAfter"]) and
            load["before"]["member_count"] == scenario.members and
            any(m["pid"] == run["pid"] and m["image"].lower() == "qing-zip.exe"
                for m in load["before"]["members"]) and
            len(row["steps"]) == len(scene.steps), "Unstable native workbench interval")
    scene.verify(row, run, load["start_ms"], load["end_ms"])
    return scene.frames


def audit(folder, report, pins=None):
    require(report["complete"] is True and "error" not in report, "Incomplete receipt")
    scenario = TESTS[report["test"]]
    require(report["preferences"] == PREFERENCES and all(
            report[k] == v for k, v in scenario.controls().items()), "Unexpected workspace inputs or seed")
    pair_audit.audit(folder, report, MODULES, validate, pins)
    require(summary(report) == report["summary"], "Workspace statistics differ")


if __name__ == "__main__":
    main(__doc__, TESTS, MODULES, summary, audit)
