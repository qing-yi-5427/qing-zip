"""Record qing-zip's own HWND on an unswitched benchmark desktop only."""
from __future__ import annotations

import math
import re
import time

from PIL import ImageStat
import win32con
import win32gui
import win32service

from benchmark import signal_crop, wait_content
from clip import FPS, PERIOD_US, Spool
from dark_surfaces import exact_match
from host import OwnedApp, digest, require
from inputs import WindowInput
from paired_ui import dispatch
from scenes import PREPARATION, SEARCH, STEPS
from transition import Transition, distance, gray, matched
from verify import validate_capture


# Leave out resizing so every image and the client crop have exactly one size.
SCENES = ("initial", *(s for s in STEPS if s not in ("narrow", "restore")))
TICKS = FPS * len(SCENES)
# The semantic calibration takes its image after 250 ms. Sample the nearest
# later sustained view, before delayed hover tips. Keep the entire second.
LANDMARK = 8  # 320 ms in the playback time base


def safe_event(name, event, width, height, dpi):
    if name == "initial":
        require(event is None, "Initial state cannot dispatch input")
    elif name in ("clear", "dismiss"):
        require(event == ["key", win32con.VK_ESCAPE], "Only Escape is permitted")
    elif name == "search":
        require(event == ["text", SEARCH], "Only the fixture search is permitted")
    else:
        require(name in SCENES and isinstance(event, list) and len(event) == 3 and
                event[0] == "click" and
                all(type(value) in (int, float) and math.isfinite(value) and
                    0 <= round(value * dpi / 96) < extent
                    for value, extent in zip(event[1:], (width, height))),
                "Unexpected action or click outside the calibrated window")
    return event


def plan(folder, trial):
    view, result = trial["window"], {}
    width, height = view["client"][2:]
    for name in SCENES:
        capture = trial["captures"][name]
        path = folder / f"{trial['case']}-{trial['build']}-00-{name}.png"
        require(capture["path"] == path.name and path.resolve().parent == folder,
                "Unexpected calibration image")
        image = validate_capture(path, capture["sha256"])
        step = trial["steps"][name]
        event = safe_event(name, step.get("event"), width, height, view["dpi"])
        if name == "initial":
            signal = signal_crop(image)
        expected = gray(image) if name in PREPARATION or name == "initial" else (
            Transition(before, image, step.get("result_box")))
        result[name] = event, expected
        before = image
    return signal, result


def private_only(app, record):
    name = record.get("desktop")
    require(type(app) is OwnedApp and app.desktop is not None and isinstance(name, str) and
            re.fullmatch(r"QzBench[0-9a-f]{32}", name) and
            win32service.GetUserObjectInformation(app.desktop, win32service.UOI_NAME) == name,
            "Only a benchmark private desktop can be recorded")
    require(app.alive() and app.pid == record["pid"] and app.pid in app.pids() and
            not record["webview_instrumented"], "Unexpected host or instrumentation")


def geometry(view, origin):
    x, y, right, bottom = view["rect"]
    width, height = view["client"][2:]
    cx, cy = origin[0] - x, origin[1] - y
    require(0 <= cx and 0 <= cy and cx + width <= right - x and cy + height <= bottom - y,
            "Client pixels outside the window")
    inset = max(6, round(view["dpi"] / 16))  # 6 logical pixels, omit rounded corners.
    w, h = (v - 2 * inset for v in (width, height))
    w, h = w - w % 2, h - h % 2
    require(512 <= w <= 2560 and 512 <= h <= 1600, "Client crop outside supported range")
    return (right - x, bottom - y), (cx + inset, cy + inset, cx + inset + w, cy + inset + h)


def pixels(app, hwnd, view, size):
    app.check(hwnd)
    require(app.pid in app.pids() and win32gui.GetWindowRect(hwnd) == view["rect"] and
            win32gui.GetClientRect(hwnd) == view["client"] and
            win32gui.GetClassName(hwnd) == view["window_class"], "Window changed before capture")
    begin = time.perf_counter()
    image = app.capture(hwnd)
    end = time.perf_counter()
    app.check(hwnd)
    require(image.size == size and win32gui.GetWindowRect(hwnd) == view["rect"] and
            win32gui.GetClientRect(hwnd) == view["client"] and
            ImageStat.Stat(image.reduce(6).convert("L")).stddev[0] > 4,
            "Window changed or supplied no usable content")
    return image, end, round((end - begin) * 1e6)


def checkpoint(row, name, index, image, expected, *, surfaces=None, proof=None):
    """Confirm the image actually shown at the calibrated point of this scene."""
    if isinstance(expected, Transition):
        score = expected.compare(image)
        ok = matched(score)
    else:
        frame = gray(image)
        score = round(distance(frame, expected), 5) if frame.size == expected.size else None
        ok = score is not None and score <= 1.5
    state = row["states"][name] = dict(frame=index, difference=score)
    if name == "dark" and not ok and surfaces:
        approved = exact_match(surfaces, score, image)
        if approved:
            require(proof and row["build"] in ("baseline", "candidate"), "Missing proof folder")
            path = proof / (row["build"] + "-dark.png")
            with path.open("xb") as stream:
                image.save(stream, "PNG")
            require(digest(path) == approved, "Recording differs from pinned RGB surface")
            state["exact_dark"] = approved
            return
    require(ok, f"Recorded state differs from the verified calibration at {name}: {score}")


# A separate visual record with exactly three scheduled acquisitions per
# scene. It never substitutes for the continuous timing validation.
SLOTS = (0, 8, 16)
SAMPLED_LANDMARK = 24


def audit_slots(samples):
    require(len(samples) == len(SCENES) * len(SLOTS), "Wrong number of scheduled samples")
    # No skipped or shifted slots. Each slot must begin and end inside
    # its own exposure window, including the last frame of each scene.
    for i, sample in enumerate(samples):
        scene, slot = divmod(i, len(SLOTS))
        due = (scene * FPS + SLOTS[slot]) * PERIOD_US
        end, cost = sample["pts_us"], sample["capture_us"]
        require(type(cost) is int and 0 < cost <= 8 * PERIOD_US and
                ((i == 0 and end == 0) or
                 (i > 0 and due - 1 <= end - cost and end <= due + 8 * PERIOD_US)),
                "Acquisition outside scheduled slot")


def record(app, hwnd, row, trial, reference, output, *, sampled=False, surfaces=None, proof=None):
    private_only(app, row)
    client = trial["window"]["client"][2:]
    WindowInput(app, hwnd).resize(*client)
    signal, expected = reference
    wait_content(app, hwnd, signal, row)
    time.sleep(.25)
    view = row["window"] = app.info(hwnd)
    require(all(view[key] == trial["window"][key] for key in
                ("monitor", "dpi", "hz", "window_class")) and
            list(view["client"][2:]) == client, "Window differs from calibration")
    size, crop = geometry(view, win32gui.ClientToScreen(hwnd, (0, 0)))
    row.update(client_crop=list(crop), samples=[], states={}, actions={})
    control = WindowInput(app, hwnd, webview=row["build"] == "baseline")
    with Spool(output, row["samples"]) as spool:
        image, start, cost = pixels(app, hwnd, view, size)
        spool.append(image.crop(crop), pts_us=0, capture_us=cost)
        shown = 0, image
        for tick in range(1, TICKS):
            scene, offset = divmod(tick, FPS)
            if sampled and offset not in SLOTS:
                continue
            due = start + tick / FPS
            time.sleep(max(0, due - time.perf_counter()))
            if not offset:
                previous = SCENES[scene - 1]
                checkpoint(row, previous, *shown, expected[previous][1])
                name = SCENES[scene]
                event = expected[name][0]
                require(time.perf_counter() - due < .15, "Action dispatch delayed")
                when = dispatch(control, event)
                row["actions"][name] = dict(pts_us=round((when - start)*1e6), event=event)
            if time.perf_counter() - due >= 1 / FPS:
                require(not sampled, "Missed scheduled acquisition")
                continue  # The playlist records exactly which earlier frames were held.
            image, end, cost = pixels(app, hwnd, view, size)
            pts = round((end - start) * 1e6)
            if pts >= TICKS * PERIOD_US:
                break
            spool.append(image.crop(crop), pts_us=pts, capture_us=cost)
            landmark = SAMPLED_LANDMARK if sampled else LANDMARK
            if pts <= (scene*FPS + landmark)*PERIOD_US:
                shown = len(row["samples"]) - 1, image
        if sampled:
            audit_slots(row["samples"])
        last = SCENES[-1]
        checkpoint(row, last, *shown, expected[last][1], surfaces=surfaces, proof=proof)
        private_only(app, row)
    return [crop[2] - crop[0], crop[3] - crop[1]]
