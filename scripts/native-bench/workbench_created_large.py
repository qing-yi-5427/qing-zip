"""Verify 2,050 ordinary inputs, an owned fast writer and the final creation receipt.

The workbench driver supplies a disposable directory, private Job and desktop.
Only the Job's worker is observed. File contents are decoded to memory.
"""
from concurrent.futures import ThreadPoolExecutor
import ctypes as c
from ctypes import wintypes
from functools import partial
from hashlib import sha256
import random
from threading import Event
import zipfile

from creation_controls import begin, choose, current
from creation_reader import contents, seven_metadata
from host import digest
from metrics import cli_metrics, kernel
from workbench import Access, launch, main, require
from workbench_created import receipt, set_check
from workbench_many_results import stamps


COUNT = 2050  # create_zip.rs probes at most 2304 entries and needs 2048 files.
SIZE = 2048
WORKER = "qzip-worker.exe"


def observe_writer(app, target, stop):
    # create_zip.rs duplicates the parent's private output handle into this
    # worker. The worker writes, then exits with 0 (or 3 for a declined job).
    # The parent syncs and publishes only after that exit. Observe the worker
    # before the destination exists so the later test worker cannot qualify.
    kernel.GetProcessIoCounters.argtypes = [wintypes.HANDLE, c.POINTER(c.c_uint64)]
    kernel.GetProcessIoCounters.restype = wintypes.BOOL
    kernel.GetExitCodeProcess.argtypes = [wintypes.HANDLE, c.POINTER(wintypes.DWORD)]
    kernel.GetExitCodeProcess.restype = wintypes.BOOL
    while not stop.is_set() and not target.exists():
        for pid in app.pids():
            if pid == app.pid:
                continue
            handle = kernel.OpenProcess(0x1000, False, pid)  # QUERY_LIMITED_INFORMATION
            if not handle:
                continue
            try:
                owned = wintypes.BOOL()
                if not kernel.IsProcessInJob(handle, int(app.job), c.byref(owned)) or not owned.value:
                    continue
                identity = cli_metrics["process_identity"](kernel, handle)
                if not identity or identity[1] != app.exe.parent / WORKER or target.exists():
                    continue
                # Keep this same kernel handle across exit, never re-open by PID.
                status = wintypes.DWORD()
                while True:
                    require(kernel.GetExitCodeProcess(handle, c.byref(status)), "No worker exit status")
                    if status.value != 259:  # STILL_ACTIVE
                        break
                    if stop.wait(.005):
                        return None
                counters = (c.c_uint64 * 6)()
                require(kernel.GetProcessIoCounters(handle, counters), "Unavailable writer I/O counters")
                return dict(pid=pid, birth=identity[0], image=WORKER, observed_before_publication=True,
                            exit=status.value, writes=counters[1], write_bytes=counters[4])
            finally:
                kernel.CloseHandle(handle)
        stop.wait(.005)
    return None


def documents(folder):
    rng = random.Random(81531)
    expected = {}
    for index in range(COUNT):
        name = f"part-{index:04}.bin"
        data = index.to_bytes(4, "little") + rng.randbytes(SIZE-4)
        with (folder/name).open("xb") as stream:
            stream.write(data)
        expected[f"{folder.name}/{name}"] = data
    return expected


def manifest(data):
    table = sha256()
    for name in sorted(data):
        table.update(name.encode("ascii") + b"\0" + sha256(data[name]).digest())
    return table.hexdigest()


def readback(exe, root, target, fmt, expected):
    folder = "documents/"
    if fmt == "zip":
        with zipfile.ZipFile(target) as archive:
            directories = [item.filename for item in archive.infolist() if item.is_dir()]
            members = [item for item in archive.infolist() if not item.is_dir()]
            require(directories in ([], [folder]) and
                    sorted(item.filename for item in members) == sorted(expected) and
                    all(item.file_size == SIZE for item in members), "ZIP manifest differs")
            return {item.filename: archive.read(item) for item in members}
    with target.open("rb") as stream:
        require(stream.read(6) == b"7z\xbc\xaf\x27\x1c", "Missing 7z signature")
    _, rows = seven_metadata(exe, root, target)
    directories, names = [], []
    for item in rows:
        name = item["Path"].replace("\\", "/")
        if item.get("Folder") == "+" or item.get("Attributes", "").startswith("D"):
            directories.append(name.rstrip("/") + "/")
        else:
            require(int(item["Size"]) == SIZE, "Unexpected 7z member size")
            names.append(name)
    require(directories in ([], [folder]) and sorted(names) == sorted(expected),
            "7z manifest differs")
    raw = contents(exe, root, target)
    require(len(raw) == COUNT * SIZE, "Wrong 7z stream size")
    return {name: raw[i*SIZE:(i+1)*SIZE] for i, name in enumerate(names)}


def large(exe, root, out, result, *, fmt):
    siblings = [exe.parent/name for name in ("qzip.exe", WORKER)]
    require(all(p.is_file() and p.resolve(strict=True) == p for p in siblings),
            "Use the packaged helper set beside qing-zip.exe")
    tools = {p.name: digest(p) for p in siblings}
    folder = root / "documents"
    target = root / f"{folder.name}.{fmt}"
    folder.mkdir()
    expected = documents(folder)
    paths = list(folder.iterdir())
    before = stamps(paths)
    require(len(before) == COUNT, "Incomplete input directory")
    result.update(format=fmt, helpers=tools, files=COUNT, bytes=COUNT*SIZE,
                  source_manifest_sha256=manifest(expected))
    with launch(exe, ["--compress-folder", folder], root/"profile", out, result) as w:
        begin(w, shell=True)
        if fmt == "7z":
            choose(w, "格式", "7Z")
        require(current(w, "格式") == fmt.upper(), "Format changed")
        set_check(w, True, result)
        w.shot("01-settings")
        require(not target.exists() and w.app.pids() == [w.app.pid], "Unexpected activity before creation")
        stop = Event()
        with ThreadPoolExecutor(max_workers=1) as pool:
            worker = pool.submit(observe_writer, w.app, target, stop)
            try:
                w.button("开始压缩", Access.BUTTON)
                receipt(w, [target], True, result)
            finally:
                stop.set()
            result["writer"] = worker.result()

    published = {folder, root/"profile", target}
    require(set(root.iterdir()) == published, "Missing or unexpected outputs")
    published_stamp = stamps([target])
    result.update(output=target.name, archive_bytes=target.stat().st_size,
                  archive_sha256=published_stamp[target.name][2])
    decoded = readback(exe, root, target, fmt, expected)
    result.update(decoded_manifest_sha256=manifest(decoded), decoded_files=len(decoded),
                  decoder="zipfile" if fmt == "zip" else "7-Zip")
    require(decoded == expected, "Member bytes differ from the input set")
    require(set(folder.iterdir()) == set(paths) and stamps(paths) == before,
            "Original names, file identities, times or contents changed")
    require(stamps([target]) == published_stamp and set(root.iterdir()) - {root/"reader-profile"} == published,
            "Archive or file set changed during readback")
    require({p.name: digest(p) for p in siblings} == tools, "Packaged helper changed")
    # IO_COUNTERS includes protocol traffic too. It provides a lower-bound
    # check on total writes, not an exact byte count for a particular file.
    row = result["writer"]
    require(row and row["exit"] == 0 and row["writes"] > 0 and row["write_bytes"] >= result["archive_bytes"],
            f"No successful pre-publication writer observed: {row}")


CASES = {fmt: partial(large, fmt=fmt) for fmt in ("zip", "7z")}


if __name__ == "__main__":
    raise SystemExit(main(CASES))
