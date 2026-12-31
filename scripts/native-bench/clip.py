"""Encode silent proof clips from a fixed list of private-window RGB samples."""
from __future__ import annotations

from bisect import bisect_right
from collections import deque
from concurrent.futures import ThreadPoolExecutor
from fractions import Fraction
import json
import os
from pathlib import Path
import shutil
import subprocess

from PIL import Image, ImageChops, ImageStat

from host import digest, require


FPS = 25  # Playback time base only. Never treated as display or application FPS.
PERIOD_US = 1_000_000 // FPS
PROOF_SIZE = 272, 192


def resample(stamps, ticks):
    """Each output tick shows the most recent completed capture, never a future frame."""
    require(stamps and stamps[0] == 0 and 0 < ticks <= 60 * FPS and
            all(isinstance(t, int) and 0 <= t < ticks * PERIOD_US for t in stamps) and
            all(a < b for a, b in zip(stamps, stamps[1:])), "Invalid capture timestamps")
    return [bisect_right(stamps, n * PERIOD_US) - 1 for n in range(ticks)]


def file_at(root, index):
    return root / f"frame-{index:04d}.png"


def write_frame(path, image):
    with path.open("xb") as output:
        image.save(output, format="PNG", compress_level=1)
    return digest(path)


class Spool:
    """Keep no more than three pending lossless samples. Never leave a capture thread."""
    def __init__(self, folder, samples):
        self.folder = folder
        self.samples = samples
        self.writes = deque()

    def __enter__(self):
        self.folder.mkdir()
        self.worker = ThreadPoolExecutor(max_workers=1, thread_name_prefix="window-png")
        return self

    def finish_one(self):
        sample, result = self.writes.popleft()
        sample["png_sha256"] = result.result()

    def append(self, image, *, pts_us, capture_us):
        require(image.mode == "RGB" and len(self.samples) < 60 * FPS, "Unexpected RGB sample")
        if len(self.writes) >= 3:
            self.finish_one()
        path = file_at(self.folder, len(self.samples))
        sample = dict(pts_us=pts_us, capture_us=capture_us)
        self.samples.append(sample)
        self.writes.append((sample, self.worker.submit(write_frame, path, image)))

    def __exit__(self, *args):
        self.worker.shutdown(wait=True)
        while self.writes:
            self.finish_one()


def playlist(folder, samples, ticks):
    """Construct all playlist members locally. No external names, protocols or streams."""
    for i, sample in enumerate(samples):
        path = file_at(folder, i)
        require(path.resolve(strict=True).parent == folder and
                digest(path) == sample["png_sha256"], "Input PNG changed")
    mapping = resample([s["pts_us"] for s in samples], ticks)
    script = folder / "clip.ffconcat"
    with script.open("x", encoding="ascii", newline="\n") as f:
        f.write("ffconcat version 1.0\n")
        for i in mapping:
            f.write(f"file '{file_at(folder, i).name}'\nduration {1/FPS:.6f}\n")
    return mapping


def command(*args):
    env = {k: v for k, v in os.environ.items() if k.upper() != "FFREPORT"}
    proc = subprocess.run(args, stdin=subprocess.DEVNULL, capture_output=True, timeout=180,
                          creationflags=subprocess.CREATE_NO_WINDOW, env=env)
    require(proc.returncode == 0, proc.stderr.decode("utf-8", "replace")[-2000:])
    return proc.stdout


def tools(directory=None):
    folder = Path(directory).resolve(strict=True) if directory else None
    paths = {}
    for name in ("ffmpeg", "ffprobe"):
        found = (folder / (name + ".exe")) if folder else shutil.which(name + ".exe")
        require(found, "Use --ffmpeg-dir to identify a local FFmpeg installation")
        exe = Path(found).resolve(strict=True)
        require(exe.is_file() and exe.name.lower() == name + ".exe", "Unexpected video tool")
        paths[name] = exe
    require(paths["ffmpeg"].parent == paths["ffprobe"].parent, "Expected one FFmpeg installation")
    return paths


def versions(paths):
    return {name: dict(sha256=digest(path),
                       version=command(path, "-version").splitlines()[0].decode("utf-8", "replace"))
            for name, path in paths.items()}


def inspect(paths, path, size, ticks):
    info = json.loads(command(paths["ffprobe"], "-v", "error", "-protocol_whitelist", "file",
                               "-count_frames", "-show_streams", "-of", "json", path))
    streams = info["streams"]
    require(len(streams) == 1, "Clip must have one silent video stream")
    v = streams[0]
    require(v["codec_type"] == "video" and v["codec_name"] == "h264" and
            v["pix_fmt"] == "yuv420p" and [v["width"], v["height"]] == list(size) and
            Fraction(v["avg_frame_rate"]) == FPS and int(v["nb_read_frames"]) == ticks and
            Fraction(v["duration"]) == Fraction(ticks, FPS), "Unexpected encoded clip")
    return dict(path=path.name, bytes=path.stat().st_size, sha256=digest(path),
                size=list(size), codec=v["codec_name"], frames=ticks, seconds=ticks / FPS)


def proof_image(image):
    return image.convert("L").resize(PROOF_SIZE, Image.Resampling.BOX)


def endpoints(paths, path, references):
    """Decode every end-of-scene image. Check placement and content, not just metadata."""
    require(len(references) in (1, 2) and len({len(r) for r in references}) == 1,
            "Missing visual reference")
    width, height = PROOF_SIZE
    columns, seconds = len(references), len(references[0])
    require(0 < seconds <= 60, "Missing scene landmarks")
    filter_ = (f"select=not(mod(n+1\\,{FPS})),"
               f"scale={columns*width}:{height}:flags=area,format=gray")
    raw = command(paths["ffmpeg"], "-hide_banner", "-nostdin", "-loglevel", "error", "-xerror",
                  "-threads", "2", "-protocol_whitelist", "file", "-i", path, "-map", "0:v:0",
                  "-an", "-sn", "-dn", "-vf", filter_, "-fps_mode", "passthrough",
                  "-frames:v", str(seconds), "-f", "rawvideo", "pipe:1")
    stride = width * columns * height
    require(len(raw) == stride * seconds, "Missing decoded endpoint")
    scores = []
    for i in range(seconds):
        decoded = Image.frombytes("L", (width*columns, height), raw[stride*i:stride*(i+1)])
        row = []
        for j, reference in enumerate(references):
            image = decoded.crop((j*width, 0, (j+1)*width, height))
            expected = proof_image(reference[i])
            error = ImageStat.Stat(ImageChops.difference(image, expected)).mean[0]
            require(error <= 5, f"Decoded scene {i}, side {j} differs from calibration: {error}")
            row.append(round(error, 4))
        scores.append(row)
    return scores


def encode(paths, folders, target, size, ticks):
    require(len(folders) in (1, 2) and all(0 < side <= 3840 and side % 2 == 0 for side in size)
            and not target.exists(), "Invalid clip layout or existing output")
    args = [paths["ffmpeg"], "-hide_banner", "-nostdin", "-loglevel", "error", "-xerror", "-n"]
    for folder in folders:
        args.extend(["-threads", "2", "-protocol_whitelist", "file", "-f", "concat", "-safe", "1",
                     "-i", folder / "clip.ffconcat"])
    if len(folders) == 2:
        args.extend(["-filter_complex", "[0:v:0][1:v:0]hstack=inputs=2[v]", "-map", "[v]"])
    else:
        args.extend(["-map", "0:v:0"])
    command(*args, "-an", "-sn", "-dn", "-map_metadata", "-1", "-map_chapters", "-1",
            "-fps_mode", "cfr", "-r", str(FPS), "-c:v", "libx264", "-crf", "16", "-preset",
            "veryfast", "-threads", "4", "-pix_fmt", "yuv420p", "-movflags", "+faststart", target)
    return inspect(paths, target, (len(folders) * size[0], size[1]), ticks)
