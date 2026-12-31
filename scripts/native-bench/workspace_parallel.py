"""Isolated interaction during two ordinary extractions. Never cancel or forward."""
from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes
import shutil

from browser import title
from host import require, temporary_data
from metrics import cli_metrics, kernel
from native_images import AB25_GUI, CURRENT, LEGACY_IMAGES
from pair_audit import point
from pair_probe import elapsed, observe, verify_event
from workbench import Access, until
from workspace_fixtures import JOBS, SEARCH, SHA, identity, payload
from workspace_views import RESULT


BUSY = "2 项任务运行中"
SORT = "按名称排序"
FIND = "搜索名称或路径"
CLEAR = "清除搜索"
QUERY = "67890"
ACTIONS = [(SORT, Access.BUTTON), (FIND, Access.EDIT), (QUERY, None),
           (CLEAR, Access.BUTTON), (SORT, Access.BUTTON)]
RUNTIME_WORKERS = {"runtime/7zip/7z.exe", "runtime/nanazip/NanaZip.Universal.Console.exe"}


def workers(row):
    worker = LEGACY_IMAGES.worker if row["sha256"] == AB25_GUI else CURRENT.worker
    return RUNTIME_WORKERS | {worker}


def worker_io(app, allowed):
    """Read counters only for the two pinned child images of this exact Job."""
    samples = []
    kernel.GetProcessIoCounters.argtypes = [wintypes.HANDLE, c.POINTER(c.c_uint64)]
    kernel.GetProcessIoCounters.restype = wintypes.BOOL
    pids = app.pids()
    require(len(pids) == 3 and app.pid in pids, "Two concurrent workers are required")
    for pid in pids:
        if pid == app.pid:
            continue
        handle = kernel.OpenProcess(0x1000, False, pid)
        require(handle, "Worker exited before its counters could be read")
        try:
            owned = wintypes.BOOL()
            require(kernel.IsProcessInJob(handle, int(app.job), c.byref(owned)) and owned.value,
                    "Worker left the private Job")
            birth, path = cli_metrics["process_identity"](kernel, handle)
            image = path.relative_to(app.exe.parent).as_posix()
            require(image in allowed, "Unexpected archive worker")
            data = (c.c_uint64 * 6)()
            require(kernel.GetProcessIoCounters(handle, data), "Unavailable worker I/O snapshot")
            samples.append(dict(pid=pid, created=birth, image=image, writes=data[1], bytes=data[4]))
        finally:
            kernel.CloseHandle(handle)
    require(app.pids() == pids, "Worker changed inside the I/O snapshot")
    return dict(elapsed_ms=elapsed(app), members=samples)


def verify_workers(load, initial, final, pid, allowed):
    require(load["before"]["member_count"] == 3 and load["stable_processes"] and
            load["start_ms"] <= initial["elapsed_ms"] < final["elapsed_ms"] <= load["end_ms"],
            "Incomplete dual-worker sampling window")
    for phase, readings in (("before", initial), ("after", final)):
        members = [(m["pid"], m["created"], m["image"]) for m in load[phase]["members"]
                   if m["pid"] != pid]
        workers = [(m["pid"], m["created"], m["image"].split("/")[-1]) for m in readings["members"]]
        require(workers == members and len(workers) == 2 and
                all(m["image"] in allowed for m in readings["members"]),
                "Worker identity differs from the Job snapshot")
    for a, b in zip(initial["members"], final["members"], strict=True):
        require(a["image"] == b["image"] and 0 <= a["writes"] < b["writes"] and
                0 <= a["bytes"] < b["bytes"], "No write progress from both extraction workers")


def read(items):
    files = sorted((i for i in items if i.role == Access.ENTRY), key=lambda i: i.rect[1])
    return dict(names=[i.name for i in files],
                busy=sum(i.name == BUSY and i.role == Access.BUTTON for i in items),
                focused=any(i.name == FIND and i.focus and i.role == Access.EDIT for i in items),
                filtered=any(i.name == CLEAR for i in items))


def matches(state, index):
    names = state["names"]
    if state["busy"] != 1:
        return False
    if index == 2:
        return names == [RESULT] and state["filtered"] is True
    expected = [f"照片-{(i if index == 4 else 99999-i):05}.txt" for i in range(len(names))]
    return (3 <= len(names) < 100 and names == expected and state["filtered"] is False and
            (index != 1 or state["focused"] is True))


def verify_files(inputs):
    root = inputs[0].parent
    require(set(root.iterdir()) == set(inputs) | {p.with_suffix("") for p in inputs if p.name in JOBS},
            "Unexpected extraction output")
    checked = {}
    for path in inputs:
        if path.name not in JOBS:
            continue
        folder = path.with_suffix("")
        count = JOBS[path.name]
        require(len(list(folder.iterdir())) == count, "Unexpected output count")
        for i in range(count):
            file = folder / f"{path.stem}-{i:05}.txt"
            require(file.read_bytes() == payload(path.stem, i), "Output content changed")
        checked[path.name] = count
    return checked


class Parallel:
    inputs = (*JOBS, SEARCH)
    steps = ["sort_desc", "search_focus", "unique", "clear", "sort_asc"]
    frames = ["01-ready.png", "02-complete.png"]

    @staticmethod
    @contextmanager
    def stage(inputs):
        # The original fixture set is shared read-only. Each launch receives
        # its own byte-identical files with a fresh ordinary output directory.
        with temporary_data() as root:
            copies = [shutil.copyfile(file, root / file.name) for file in inputs]
            require(identity(copies) == {k: SHA[k] for k in Parallel.inputs}, "Staged input changed")
            yield copies

    @staticmethod
    def ready(w, row):
        w.ax.find(SEARCH, Access.TAB, timeout=48)
        w.button(SEARCH, Access.TAB)
        title(w, SEARCH)
        w.ax.find("照片-00000.txt", Access.ENTRY, timeout=48)
        w.shot("01-ready")

    @staticmethod
    def submit(w, inputs, row):
        row["targets"] = []
        for path in inputs:
            name = path.name
            if name not in JOBS:
                continue
            w.button(name, Access.TAB)
            w.wait_for(name[:-4] + "-00000.txt", Access.ENTRY)
            destination = path.with_suffix("")
            require(not destination.exists(), "Output directory already exists")
            w.button("解压到", Access.BUTTON)
            w.wait_for("预计位置  " + str(destination))
            w.absent("整包解压并通过检查后，将原包移到回收站")
            row["targets"].append(destination.name)
            w.button("解压", Access.BUTTON)
            w.absent("保存到")
        w.wait_for(BUSY, Access.BUTTON)
        w.button(SEARCH, Access.TAB)
        title(w, SEARCH)
        until(lambda: matches(read(w.ax.snapshot()), 4) and len(w.app.pids()) == 3,
              "No concurrent engine interval", timeout=5)

    @staticmethod
    def exercise(w, row):
        row["ioBefore"] = worker_io(w.app, workers(row))
        row["points"] = []
        for index, (command, role) in enumerate(ACTIONS):
            xy = w.ax.point(command, role) if role is not None else None
            row["points"].append(xy)
            sent = w.input.click(*xy) if xy is not None else w.input.text(command)
            row["steps"].append(observe(w, sent, [index, command], read,
                                        lambda state: matches(state, index), 2))
        row["ioAfter"] = worker_io(w.app, workers(row))

    @staticmethod
    def complete(w, row):
        w.button("任务", Access.BUTTON)
        for name in JOBS:
            prefix = "智能解压  ·  " + name + "  ·  "
            until(lambda: any(i.name.startswith(prefix) and "已完成" in i.name
                              for i in w.ax.snapshot()), "Incomplete " + name, timeout=90)
        until(lambda: w.app.pids() == [w.app.pid], "Workers did not finish")
        w.shot("02-complete")

    @staticmethod
    def verify(row, run, start, end):
        verify_workers(row["resources"], row["ioBefore"], row["ioAfter"], run["pid"], workers(row))
        require(row["targets"] == [name[:-4] for name in JOBS] and
                row["verified"] == JOBS, "Unverified outputs")
        start, end = row["ioBefore"]["elapsed_ms"], row["ioAfter"]["elapsed_ms"]
        for i, ((command, role), xy, event) in enumerate(zip(ACTIONS, row["points"], row["steps"], strict=True)):
            if role is not None:
                point(run["window"], xy)
            else:
                require(xy is None, "Typed query was not posted as text")
            start = verify_event(event, [i, command], lambda s: matches(s, i), start, end, 2)
