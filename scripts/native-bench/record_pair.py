"""Private, release-only, silent window recordings. Default mode is offline preflight."""
from __future__ import annotations

import argparse
import hashlib
from io import BytesIO
from datetime import datetime, timezone
import json
from pathlib import Path
import re
import shutil
from tempfile import TemporaryDirectory

from audit_pair import validate
from benchmark import binding, fixture
import clip
import dark_surfaces
from gallery import SCENES as TITLES
from host import digest, private_app, require, temporary_data
from metrics import platform_info
from paired_ui import build_binding
from stage_release import verify_release
from transition import matched
from verify import read, validate_capture, validate_package
from scenes import PREPARATION
from window_capture import (LANDMARK, SAMPLED_LANDMARK, SCENES, SLOTS, TICKS,
                            audit_slots, plan, record)


ROLES = ("baseline", "candidate")
CLIPS = (*ROLES, "side-by-side")


def checked_builds(baseline, candidate, receipt):
    expected = verify_release(baseline.parent.parent)
    actual = dict(baseline=binding(baseline), candidate=build_binding(candidate, False))
    validate_package(actual["baseline"], expected, "qing-zip.exe")
    require(all(path.name == "qing-zip.exe" for path in (baseline, candidate)) and
            actual["baseline"]["sha256"] != actual["candidate"]["sha256"] and
            actual == receipt["builds"], "Executable, package or build receipt changed")
    return actual


def calibrated(data, case, role):
    return next(r for r in data["trials"]
                if r["case"] == case and r["build"] == role and r["rep"] == 0)


def check_dark(row, surfaces, primary, folder):
    """Check full-window identity and the exact crop used in the playlist."""
    state = row["states"]["dark"]
    require(surfaces and primary and folder and row["build"] in ROLES,
            "Missing verified calibration")
    path = folder / (row["build"] + "-dark.png")
    require(path.resolve(strict=True) == path, "Unexpected alternate proof path")
    frame = validate_capture(path, state["exact_dark"])
    score = primary.compare(frame)
    approved = dark_surfaces.exact_match(surfaces, score, frame)
    require(approved and approved == state["exact_dark"] and score == state["difference"],
            "Unverified full dark surface")
    encoded = BytesIO()
    frame.crop(row["client_crop"]).save(encoded, format="PNG", compress_level=1)
    sample = row["samples"][state["frame"]]
    require(hashlib.sha256(encoded.getbuffer()).hexdigest() == sample["png_sha256"],
            "Dark proof differs from the encoded sample")


def audit_row(row, trial, *, sampled=False, surfaces=None, primary=None, proof=None):
    require(row["build"] == trial["build"] and row["case"] == trial["case"] and
            row["archive_sha256"] == trial["archive_sha256"] and
            re.fullmatch(r"QzBench[0-9a-f]{32}", row["desktop"]) and
            not row["webview_instrumented"] and not row.get("forced_cleanup") and
            row["exit"] == 0 and not row["children_after_grace"], "Incomplete recording trial")
    require(list(row["window"]["client"]) == trial["window"]["client"] and
            all(row["window"][key] == trial["window"][key] for key in
                ("monitor", "dpi", "hz", "window_class")), "Unexpected window")
    samples = row["samples"]
    stamps = [s["pts_us"] for s in samples]
    mapping = clip.resample(stamps, TICKS)
    require(all(re.fullmatch("[0-9a-f]{64}", s["png_sha256"]) for s in samples),
            "Missing source digest")
    if sampled:
        audit_slots(samples)
        require(set(mapping) == set(range(len(samples))), "Unseen scheduled sample")
    else:
        require(all(0 < s["capture_us"] < 250_000 for s in samples) and
                all(b - a <= 250_000 for a, b in zip(stamps, [*stamps[1:], TICKS * clip.PERIOD_US])),
                "Excessive sampling gap")
    require(mapping == row["source_frames"] and list(row["states"]) == list(SCENES) and
            list(row["actions"]) == list(SCENES[1:]), "Reordered scene or altered playback")
    landmark = SAMPLED_LANDMARK if sampled else LANDMARK
    for second, name in enumerate(SCENES):
        state = row["states"][name]
        require(mapping[second*clip.FPS + landmark] == state["frame"],
                "Playback endpoint differs from calibrated sample")
        score = state["difference"]
        if "exact_dark" in state:
            require(name == "dark", "Wrong scene for alternate proof")
            check_dark(row, surfaces, primary, proof)
        else:
            require((0 <= score <= 1.5) if name == "initial" or name in PREPARATION
                    else (len(score) == 3 and min(score) >= 0 and matched(score)),
                    "Calibration mismatch")
        if second:
            action = row["actions"][name]
            if sampled:
                first = samples[second * len(SLOTS)]
                require(action["pts_us"] <= first["pts_us"] - first["capture_us"] + 1,
                        "Action followed scheduled acquisition")
            require(action["event"] == trial["steps"][name]["event"] and
                    0 <= action["pts_us"] - second * 1_000_000 < 150_000,
                    "Unexpected input or action drift")


def images_for(row, trial, folder, size):
    left, top, right, bottom = row["client_crop"]
    inset = max(6, round(row["window"]["dpi"] / 16))
    require([right-left, bottom-top] == size and min(left, top) >= inset and
            all(value > 512 and value % 2 == 0 for value in size), "Invalid recording crop")
    refs = []
    for name in SCENES:
        src = trial["captures"][name]
        image = validate_capture(folder / src["path"], src["sha256"])
        require(right <= image.width - inset and bottom <= image.height - inset,
                "Crop reached nonclient edges")
        refs.append(clip.proof_image(image.crop(row["client_crop"])))
    return refs


def audit_movies(folder, data, paths, paired, trials):
    require(set(data["movies"]) == set(CLIPS) and data["playback_hz"] == clip.FPS and
            data["scenes"] == list(SCENES), "Missing paired movies")
    refs = [images_for(row, trials[row["build"]], paired.parent, data["size"])
            for row in data["trials"]]
    errors = {}
    for name, reference in zip(CLIPS, (refs[:1], refs[1:], refs)):
        w, h = data["size"]
        if name == "side-by-side":
            w *= 2
        result = clip.inspect(paths, folder / (name + ".mp4"), (w, h), TICKS)
        require(result == data["movies"][name], "Clip digest, size or stream changed")
        errors[name] = clip.endpoints(paths, folder / (name + ".mp4"), reference)
    return errors


def comparison(data):
    lines = [
        "# qing-zip 窗口录像",
        "",
        "[左右对照](side-by-side.mp4) · [0.18.0 原尺寸](baseline.mp4) · "
        "[原生候选原尺寸](candidate.mp4) · [采集记录](recording.json)",
        "",
        "左侧为 0.18.0，右侧为原生候选。两次独立采集使用相同的临时归档和操作时间表。"
        "屏幕上没有切换到这两个桌面。画面来自各自窗口内部，可能显示测试路径，仅供本地复核。",
        "",
        f"每段 {len(SCENES)} 秒，单窗 {data['size'][0]}×{data['size'][1]} 物理像素。"
        f"文件按每秒 {clip.FPS} 帧回放，采样空档沿用最近一次完成的图像。"
        "采集会影响应用运行，不能换算成应用帧率、帧延迟或实际呈现时间。",
        "",
        "| 构建 | 采样总数 | 视频使用的采样数 | 重复使用次数 | 最大采样间隔 |",
        "| --- | ---: | ---: | ---: | ---: |",
    ]
    if data.get("sampled"):
        lines[0] = "# qing-zip 窗口低频采样录像"
        lines[4] += (" 每段操作占一秒。在每秒的 0、320、640 毫秒启动三次采集，"
                     "首幅就绪时开始计时。逐帧保留真实完成时间，逐秒复核画面。"
                     "本项仅供观察布局与操作顺序，常规录像的连续采样检查另行报告。")
    for role, row in zip(("0.18.0", "原生候选"), data["trials"]):
        stamps = [s["pts_us"] for s in row["samples"]]
        count = len(set(row["source_frames"]))
        gap = max(b-a for a, b in zip(stamps, stamps[1:]))
        lines.append(f"| {role} | {len(stamps)} | {count} | {TICKS-count} | {gap/1000:.2f} ms |")
    for row in data["trials"]:
        if sha := row["states"]["dark"].get("exact_dark"):
            role = row["build"]
            lines.extend(["", f"已逐像素核对 [{role} 深色原图]({role}-dark.png)，"
                          f"与预先登记的校准图 SHA-256 相同（`{sha}`）。"])
    lines.extend(["", "| 秒 | 场景 | 旧版派发时间 | 新版派发时间 |",
                  "| ---: | --- | ---: | ---: |"])
    for n, scene in enumerate(SCENES):
        amounts = [f"{r['actions'][scene]['pts_us']/1e6:.3f} s" if n else "已载入"
                   for r in data["trials"]]
        lines.append(f"| {n} | {TITLES[scene]} | {amounts[0]} | {amounts[1]} |")
    lines.extend(["", "### SHA-256", ""])
    # Initial local ab3 evidence predates the executable digests in Markdown.
    # Its JSON already includes the complete runtime identities.
    if data.get("summary_version", 1) >= 2:
        for name, item in data["builds"].items():
            lines.append(f"- {name} qing-zip.exe `{item['sha256']}`")
    for item in data["movies"].values():
        lines.append(f"- {item['path']} `{item['sha256']}`")
    return "\n".join(lines) + "\n"


def evaluate(args, paths):
    paired = args.paired.resolve(strict=True)
    baseline = args.release.resolve(strict=True) / "release" / "qing-zip.exe"
    candidate = args.candidate.resolve(strict=True)
    receipt = read(paired)
    platform = json.loads(json.dumps(platform_info()))
    require(not receipt["diagnostic"] and args.case in receipt["cases"] and
            receipt["platform"] == platform, "Expected a matching machine and Release calibration")
    builds = checked_builds(baseline, candidate, receipt)
    findings = validate(paired, receipt, validate_capture)
    trials = {r: calibrated(receipt, args.case, r) for r in ROLES}
    plans = {r: plan(paired.parent, t) for r, t in trials.items()}
    surfaces = {r: dark_surfaces.references(paired.parent, receipt, t) for r, t in trials.items()}

    def check_row(row, folder):
        role = row["build"]
        audit_row(row, trials[role], sampled=args.sampled, surfaces=surfaces[role],
                  primary=plans[role][1]["dark"][1], proof=folder)

    data = dict(complete=False, summary_version=2,
                started=datetime.now(timezone.utc).isoformat(), case=args.case,
                calibration_sha256=digest(paired), calibration_warnings=findings,
                builds=builds, platform=platform, encoders=clip.versions(paths),
                scenes=list(SCENES), playback_hz=clip.FPS, sampled=args.sampled,
                landmark_ms=(SAMPLED_LANDMARK if args.sampled else LANDMARK)*1000//clip.FPS,
                trials=[], movies={},
                scope="Two separate unswitched desktops. Own PrintWindow client interior only. "
                      "No audio, external input, interpolation, physical display or FPS measurement. "
                      "Left baseline, right candidate. Temporary file paths may be visible.",
                scripts={p.name: digest(p) for p in Path(__file__).parent.glob("*.py")})
    if args.verify:
        prior = read(args.verify)
        require(prior.get("sampled", False) is args.sampled and prior["complete"],
                "Recording mode differs or recording did not finish")
        for key in ("case", "calibration_sha256", "builds", "platform", "encoders", "landmark_ms"):
            require(prior[key] == data[key], "Different recording " + key)
        require([row["build"] for row in prior["trials"]] == list(ROLES),
                "Wrong recording order")
        for row in prior["trials"]:
            check_row(row, args.verify.resolve().parent)
        errors = audit_movies(args.verify.resolve().parent, prior, paths, paired, trials)
        require(errors == prior["endpoint_mae"], "Decoded scenes no longer match this receipt")
        require((args.verify.parent/"recording.md").read_text(encoding="utf-8") == comparison(prior),
                "The recording summary differs from the evidence")
        print("Verified both trials and all three silent clips")
        return
    # Keep the account name from the per-user temporary directory out of the
    # extraction preview. The selected archive is still a synthetic fixture.
    # Keep the length of the fixture's last folder consistent with
    # paired_ui so path wrapping does not move the other controls.
    with temporary_data() as root, TemporaryDirectory(
            prefix="qing-native-",
            dir=args.release.resolve(strict=True)) as directory:
        source = fixture(Path(directory), args.case)
        expected = digest(source)
        require(all(t["archive_sha256"] == expected for t in trials.values()),
                "Wrong recording fixture")
        if not args.record:
            print(f"Preflight only. Validated {args.case}, {len(SCENES)} scenes, both packages "
                  "and all calibration captures. No GUI was launched.")
            return
        require(shutil.disk_usage(root).free > 2 * 1024**3, "Insufficient scratch space")
        out = args.record.resolve()
        out.mkdir(parents=True, exist_ok=False)
        try:
            folders = [root / r for r in ROLES]
            for exe, role, folder in zip((baseline, candidate), ROLES, folders):
                row = dict(build=role, case=args.case, archive_sha256=expected)
                data["trials"].append(row)
                with private_app(exe, [source], root / (role + "-profile"), row) as app:
                    size = record(app, app.hwnd(), row, trials[role], plans[role], folder,
                                  sampled=args.sampled, surfaces=surfaces[role], proof=out)
                require(data.setdefault("size", size) == size and digest(source) == expected,
                        "Size or archive changed")
                row["source_frames"] = clip.playlist(folder, row["samples"], TICKS)
                check_row(row, out)
                print("Closed and verified", role, len(row["samples"]), "samples", flush=True)
            require(checked_builds(baseline, candidate, receipt) == builds and
                    digest(paired) == data["calibration_sha256"], "Input changed during capture")
            for name, sources in zip(CLIPS, (folders[:1], folders[1:], folders)):
                data["movies"][name] = clip.encode(paths, sources, out / (name + ".mp4"),
                                                    data["size"], TICKS)
            data["endpoint_mae"] = audit_movies(out, data, paths, paired, trials)
            with (out / "recording.md").open("x", encoding="utf-8") as page:
                page.write(comparison(data))
            data["complete"] = True
        except Exception as error:
            data["error"] = repr(error)
            raise
        finally:
            with (out / "recording.json").open("x", encoding="utf-8") as stream:
                json.dump(data, stream, indent=2, ensure_ascii=False)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--release", type=Path, required=True, help="Pinned baseline evidence directory")
    p.add_argument("--candidate", type=Path, required=True, help="Packaged Release qing-zip.exe")
    p.add_argument("--paired", type=Path, required=True, help="Same build's validated paired.json")
    p.add_argument("--case", choices=("archive", "large"), default="large")
    p.add_argument("--ffmpeg-dir", type=Path, help="Trusted installation with ffmpeg and ffprobe")
    p.add_argument("--sampled", action="store_true",
                   help="Three scheduled samples per second for layout review only")
    mode = p.add_mutually_exclusive_group()
    mode.add_argument("--record", type=Path, help="Launch the private GUIs and create a new folder")
    mode.add_argument("--verify", type=Path, help="Offline verification of recording.json and clips")
    args = p.parse_args()
    evaluate(args, clip.tools(args.ffmpeg_dir))


if __name__ == "__main__":
    main()
