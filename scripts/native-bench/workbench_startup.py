"""Observe first-archive reuse in a disposable process, never a timing trial."""
import json
import subprocess

from creation_reader import checked_reader
from host import digest, environment, private_app, require
from workbench import Access, TEXT, Window, archive, main

MIB = 1 << 20
FIRST = "首页.txt"
SECOND = "附录.txt"


def sample_zip(root, stem, marker):
    path = root / stem
    path.write_bytes(archive({marker: TEXT}))
    return path, marker


def sample_7z(exe, root, size):
    """Use a plain stored 7z. Measure its overhead to land exactly on the boundary."""
    tool = checked_reader(exe, False)
    source = root / FIRST
    output = root / "手册.7z"
    env = environment(root / "creator", False, {})
    payload_bytes = size - 1024
    for path in (root / "measure.7z", output):
        source.write_bytes(bytes(payload_bytes))
        command = [tool, "a", "-t7z", "-mx=0", "-mhc=off", "-mtm=off", "-bsp0",
                   path.name, "--", source.name]
        process = subprocess.run(command, cwd=root, stdin=subprocess.DEVNULL,
                                 capture_output=True, timeout=30, env=env,
                                 creationflags=subprocess.CREATE_NO_WINDOW)
        require(process.returncode == 0, "Failed to create ordinary 7z input")
        payload_bytes += size - path.stat().st_size
    require(output.stat().st_size == size, "Incorrect 7z boundary sample")
    return output, FIRST


def identity(path):
    info = path.stat()
    return info.st_ino, info.st_size, info.st_mtime_ns, digest(path)


def exercise(exe, root, out, result, samples, *, expected):
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Expected an isolated build")
    paths = [path for path, _ in samples]
    before = [identity(path) for path in paths]
    run = {}
    result["runs"] = [run]
    profile = root / "profile"
    options = {"QING_ZIP_LAUNCH_TIMES": "1"} if expected is not None else {}
    with private_app(exe, paths, profile, run, extra_env=options) as app:
        w = Window(app, out, run)
        # The last queued tab opens last. Walk back through all earlier tabs
        # to ensure no entry vector was used for the wrong archive.
        for i, (path, marker) in enumerate(reversed(samples)):
            w.wait_for(path.name, Access.TAB)
            if i:
                w.button(path.name, Access.TAB)
            w.wait_for(marker, Access.ENTRY)
            w.shot(f"{i+1:02}-entries")
    require(before == [identity(path) for path in paths], "Opening a listing changed an input")
    result.update(sizes=[entry[1] for entry in before], sources_preserved=True)
    traces = list((profile / "temp").glob("launch-*.json"))
    if expected is None:
        require(not traces, "Default startup wrote a diagnostic trace")
        result["trace_disabled"] = True
        return
    require(traces == [profile / "temp" / f"launch-{run['pid']}.json"], "Missing private trace")
    trace = json.loads(traces[0].read_bytes())
    require(set(trace) == {"entry_unix_us", "marks_us", "listings"}
            and type(trace["entry_unix_us"]) is int, "Unexpected startup metadata")
    marks = dict(trace["marks_us"])
    require(len(marks) == len(trace["marks_us"])
            and all(k.isascii() and k.replace("_", "").isalpha() and type(v) is int and v >= 0
                    for k, v in marks.items()), "Unexpected startup event")
    require(marks["requests_ready"] <= marks["startup_drained"] <= marks["listing_received"],
            "Startup delivery was out of order")
    counts = trace["listings"]
    wanted = dict(prepared=expected, reused=expected, fallback=len(paths)-expected)
    require(counts == wanted, f"Listing decisions {counts} differ from {wanted}")
    result.update(listings=counts, marks_us=marks)


def default_off(exe, root, out, result):
    exercise(exe, root, out, result, [sample_zip(root, "默认.zip", FIRST)], expected=None)


def first_zip(exe, root, out, result):
    exercise(exe, root, out, result, [sample_zip(root, "手册.ZIP", FIRST)], expected=1)


def first_of_two(exe, root, out, result):
    samples = [sample_zip(root, "手册.zip", FIRST), sample_zip(root, "索引.zip", SECOND)]
    exercise(exe, root, out, result, samples, expected=1)


def at_7z_limit(exe, root, out, result):
    exercise(exe, root, out, result, [sample_7z(exe, root, MIB)], expected=1)


def past_7z_limit(exe, root, out, result):
    exercise(exe, root, out, result, [sample_7z(exe, root, MIB + 1)], expected=0)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (
        default_off, first_zip, first_of_two, at_7z_limit, past_7z_limit)}))
