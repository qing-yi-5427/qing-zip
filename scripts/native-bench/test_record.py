"""Private recorder safety and timing checks with synthetic pixels. No GUI."""
from __future__ import annotations

import copy
from pathlib import Path
import shutil
import unittest
from unittest.mock import Mock, patch

from PIL import Image, ImageDraw

import clip
from host import OwnedApp, temporary_data
import record_pair
from transition import Transition, gray
from window_capture import checkpoint
from window_capture import LANDMARK, SCENES, TICKS, geometry, pixels, private_only, record, safe_event


class Ownership(unittest.TestCase):
    def test_only_the_exact_private_desktop_and_job_are_accepted(self):
        app = OwnedApp(Path("qing-zip.exe"), 22, object(), object(), object(), Path("."), 1)
        app.alive = Mock(return_value=True)
        app.pids = Mock(return_value=[22])
        row = dict(desktop="QzBench" + "0"*32, pid=22, webview_instrumented=False)
        with patch("window_capture.win32service.GetUserObjectInformation") as name:
            name.return_value = row["desktop"]
            private_only(app, row)
            for changes in (dict(pid=27), dict(webview_instrumented=True), dict(desktop="Default")):
                with self.assertRaises(RuntimeError):
                    private_only(app, {**row, **changes})
            name.return_value = "Default"
            with self.assertRaisesRegex(RuntimeError, "private desktop"):
                private_only(app, row)
            name.return_value = row["desktop"]
            app.pids.return_value = []
            with self.assertRaisesRegex(RuntimeError, "host"):
                private_only(app, row)
            app.desktop = None
            with self.assertRaisesRegex(RuntimeError, "private desktop"):
                private_only(app, row)
            with self.assertRaisesRegex(RuntimeError, "private desktop"):
                private_only(Mock(), row)

    def test_only_client_interior_with_even_dimensions(self):
        info = dict(dpi=144, rect=(30, 50, 1702, 1263), client=(0, 0, 1651, 1200))
        size, crop = geometry(info, (41, 51))
        self.assertEqual(size, (1672, 1213))
        self.assertEqual(crop, (20, 10, 1652, 1192))
        for point in [(30, 49), (29, 50), (31, 99), (120, 50)]:
            with self.assertRaisesRegex(RuntimeError, "outside"):
                geometry(info, point)
        with self.assertRaisesRegex(RuntimeError, "supported"):
            geometry({**info, "client": [0, 0, 500, 650]}, (30, 50))

    def test_changed_owner_and_black_frame_abort(self):
        app = Mock(pid=11)
        view = dict(rect=(30, 50, 930, 750), client=(0, 0, 880, 670), window_class="fake")
        with patch("window_capture.win32gui") as gui:
            app.pids.return_value = [22]
            with self.assertRaisesRegex(RuntimeError, "changed"):
                pixels(app, 444, view, (900, 700))
            app.capture.assert_not_called()
            app.pids.return_value = [11]
            gui.GetWindowRect.return_value = view["rect"]
            gui.GetClientRect.return_value = view["client"]
            gui.GetClassName.return_value = "fake"
            app.capture.return_value = Image.new("RGB", (900, 700), "black")
            with self.assertRaisesRegex(RuntimeError, "usable content"):
                pixels(app, 444, view, (900, 700))
            app.check.side_effect = [None, RuntimeError("ownership lost")]
            with self.assertRaisesRegex(RuntimeError, "ownership lost"):
                pixels(app, 444, view, (900, 700))

    def test_no_unexpected_keyboard_or_resize_events(self):
        self.assertEqual(safe_event("dismiss", ["key", 27], 980, 800, 144), ["key", 27])
        for name, event in [
            ("initial", ["click", 2, 3]), ("search", ["text", "x"]),
            ("clear", ["key", 13]), ("narrow", ["resize", 900, 900]),
            ("light", ["click", 999, 20]), ("tools", ["click", 20, -10]),
            ("tools", ["click", 2, float("nan")]), ("sort_desc", ["key", 46]),
        ]:
            with self.subTest(name=name, event=event), self.assertRaises(RuntimeError):
                safe_event(name, event, 980, 800, 144)


class Playback(unittest.TestCase):
    def test_virtual_clock_skips_capture_slots_but_dispatches_all_scenes_once(self):
        view = dict(dpi=96, rect=(30, 50, 630, 650), client=(0, 0, 600, 600),
                    hz=160, monitor="synthetic", window_class="fake")
        trial = dict(window={**view, "client": list(view["client"])})
        app, spool, clock = Mock(), Mock(), [0.]
        app.info.return_value = view
        row = dict(build="candidate")
        image = Image.new("RGB", (600, 600), "white")
        expected = {s: ([s], gray(image)) for s in SCENES}

        def capture(*args):
            cost = 101_000 if len(row["samples"]) == 38 else 9_000
            clock[0] += cost / 1e6
            return image, clock[0], cost

        def advance(delta):
            clock[0] += delta

        def append(frame, **sample):
            self.assertEqual(frame.size, (588, 588))
            row["samples"].append(sample)

        spool.append.side_effect = append
        with patch("window_capture.Spool") as writer, patch("window_capture.time") as timer, \
                patch("window_capture.WindowInput"), patch("window_capture.wait_content"), \
                patch("window_capture.win32gui.ClientToScreen", return_value=(30, 50)), \
                patch("window_capture.dispatch", side_effect=lambda *_: clock[0]) as send, \
                patch("window_capture.pixels", side_effect=capture), \
                patch("window_capture.private_only"):
            writer.return_value.__enter__.return_value = spool
            timer.sleep.side_effect = advance
            timer.perf_counter.side_effect = lambda: clock[0]
            self.assertEqual(record(app, 0, row, trial, (None, expected), None), [588, 588])
        self.assertEqual([s.args[1][0] for s in send.call_args_list], list(SCENES[1:]))
        self.assertLess(len(row["samples"]), TICKS)
        mapping = clip.resample([s["pts_us"] for s in row["samples"]], TICKS)
        for index, name in enumerate(SCENES):
            self.assertEqual(row["states"][name]["frame"], mapping[index*clip.FPS+LANDMARK])

    def test_most_recent_held_without_interpolation(self):
        self.assertEqual(clip.resample([0, 43_000, 80_000, 141_000], 5), [0, 0, 2, 2, 3])
        for stamps in ([], [1], [0, 0], [0, -1], [0, 80_000]):
            with self.assertRaisesRegex(RuntimeError, "timestamps"):
                clip.resample(stamps, 2)

    def test_source_change_detected_before_encoding(self):
        with temporary_data() as root:
            samples = []
            with clip.Spool(root/"window", samples) as writer:
                writer.append(Image.new("RGB", (64, 64), "blue"), pts_us=0, capture_us=10)
            clip.file_at(root/"window", 0).write_bytes(b"changed")
            with self.assertRaisesRegex(RuntimeError, "PNG changed"):
                clip.playlist(root/"window", samples, 1)

    def test_exact_alternate_reuses_the_captured_source_only(self):
        with temporary_data() as folder:
            light = Image.new("RGB", (720, 900), "#eeeeee")
            dark = Image.new("RGB", light.size, "#222222")
            alt = Image.new("RGB", light.size, "#242424")
            for frame in (light, dark, alt):
                ImageDraw.Draw(frame).rectangle((35, 35, 210, 110), fill="white")
            change = Transition(light, dark)
            reference = folder / "original.png"
            alt.save(reference, "PNG")
            key = record_pair.digest(reference)
            frames = {key: alt}
            crop = [9, 9, 711, 891]
            actual = clip.write_frame(folder / "sample.png", alt.crop(crop))
            row = dict(build="baseline", states={}, client_crop=crop,
                       samples=[dict(png_sha256=actual)])
            with self.assertRaisesRegex(RuntimeError, "Recorded state"):
                checkpoint(row, "dark", 0, alt, change)
            checkpoint(row, "dark", 0, alt, change, surfaces=frames, proof=folder)
            record_pair.check_dark(row, frames, change, folder)
            with self.assertRaisesRegex(RuntimeError, "Missing verified"):
                record_pair.check_dark(row, {}, change, folder)
            with self.assertRaisesRegex(RuntimeError, "Unverified full"):
                record_pair.check_dark(row, {key: dark}, change, folder)
            row["samples"][0]["png_sha256"] = "a" * 64
            with self.assertRaisesRegex(RuntimeError, "encoded sample"):
                record_pair.check_dark(row, frames, change, folder)

    def test_record_audit_rejects_incomplete_or_reordered_evidence(self):
        common = dict(build="candidate", case="large", archive_sha256="a"*64)
        view = dict(client=(0, 0, 1650, 1200), dpi=144, monitor="mock", hz=160,
                    window_class="fake")
        trial = dict(**common, steps={name: dict(event=[name]) for name in SCENES},
                     window={**view, "client": list(view["client"])})
        samples = [dict(pts_us=i*clip.PERIOD_US, capture_us=1234, png_sha256="b"*64)
                   for i in range(TICKS)]
        states = {name: dict(frame=i*clip.FPS+LANDMARK, difference=(
            0 if name in ("initial", "search_focus", "light") else [.01, .9, 0]))
                  for i, name in enumerate(SCENES)}
        actions = {name: dict(pts_us=i*1_000_000+1000, event=[name])
                   for i, name in enumerate(SCENES) if i}
        row = dict(**common, desktop="QzBench"+"a"*32, window=view, samples=samples,
                   source_frames=list(range(TICKS)), states=states, actions=actions, exit=0,
                   children_after_grace=[], webview_instrumented=False)
        record_pair.audit_row(row, trial)
        for change in (
            lambda d: d.update(children_after_grace=[22]),
            lambda d: d["samples"][1].update(capture_us=300_000),
            lambda d: d["states"]["files"].update(frame=111),
            lambda d: d["states"]["tools"].update(difference=[.18, .2, 0]),
            lambda d: d["actions"]["search"].update(pts_us=1),
            lambda d: d["source_frames"].reverse(),
        ):
            bad = copy.deepcopy(row)
            change(bad)
            with self.assertRaises(RuntimeError):
                record_pair.audit_row(bad, trial)


        # A scheduled recording has a different proof. It must never pass
        # the continuous recorder's gap checks, or vice versa.
        with self.assertRaises(RuntimeError):
            record_pair.audit_row(row, trial, sampled=True)
        stamps = [0 if not i and not slot else i*1_000_000 + slot + 280_000
                  for i in range(len(SCENES)) for slot in (0, 320_000, 640_000)]
        row["samples"] = [dict(pts_us=t, capture_us=260_000, png_sha256="c"*64)
                          for t in stamps]
        row["source_frames"] = clip.resample(stamps, TICKS)
        for i, value in enumerate(row["states"].values()):
            value["frame"] = i*3 + 2
        record_pair.audit_row(row, trial, sampled=True)
        with self.assertRaises(RuntimeError):
            record_pair.audit_row(row, trial)
        for change in (
            lambda d: d["samples"].pop(),
            lambda d: d["samples"][2].update(capture_us=300_000),
            lambda d: d["samples"][1].update(pts_us=645_000),
            lambda d: d["actions"]["sort_desc"].update(pts_us=1_085_000),
            lambda d: d["states"]["search"].update(difference=[.8, .9, 0]),
            lambda d: d["source_frames"].reverse(),
        ):
            bad = copy.deepcopy(row)
            change(bad)
            with self.assertRaises(RuntimeError):
                record_pair.audit_row(bad, trial, sampled=True)

    @unittest.skipUnless(shutil.which("ffmpeg.exe") and shutil.which("ffprobe.exe"),
                         "Local FFmpeg tools required for stream validation")
    def test_single_and_paired_silent_clips_decode(self):
        paths = clip.tools()
        with temporary_data() as root:
            sources, references = [], []
            for name, colour in [("left", "red"), ("right", "lime")]:
                rows = []
                folder = root / name
                sources.append(folder)
                with clip.Spool(folder, rows) as spool:
                    for t in (0, 90_000, 255_000, 610_000, 880_000):
                        frame = Image.new("RGB", (128, 96), colour)
                        frame.paste("black", (t//10_000, 20, t//10_000+20, 40))
                        spool.append(frame, pts_us=t, capture_us=10)
                    references.append([frame])
                clip.playlist(folder, rows, clip.FPS)
            for n in (1, 2):
                path = root / f"test-{n}.mp4"
                movie = clip.encode(paths, sources[:n], path, (128, 96), clip.FPS)
                self.assertEqual(movie["size"], [128*n, 96])
                self.assertEqual(movie["seconds"], 1)
                self.assertEqual(len(clip.endpoints(paths, path, references[:n])[0]), n)
                if n == 2:
                    with self.assertRaisesRegex(RuntimeError, "Decoded scene"):
                        clip.endpoints(paths, path, references[::-1])
                with self.assertRaisesRegex(RuntimeError, "Decoded scene"):
                    clip.endpoints(paths, path, [[Image.new("RGB", (128, 96), "white")]] * n)
                with self.assertRaisesRegex(RuntimeError, "existing output"):
                    clip.encode(paths, sources[:n], path, (128, 96), clip.FPS)
                with self.assertRaisesRegex(RuntimeError, "encoded clip"):
                    clip.inspect(paths, path, (150, 96), clip.FPS)


if __name__ == "__main__":
    unittest.main()
