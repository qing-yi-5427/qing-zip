"""Disposable shell profile regression. Use the normal --exe and --out arguments."""
from functools import partial
import hashlib
import json
from pathlib import Path

import win32con as wc

from host import environment
from workbench import Access, ROOT as PROJECT, archive, launch, main, require, same_tree, until


def identity(file):
    info = file.stat()
    return (info.st_dev, info.st_ino, info.st_mtime_ns, info.st_size,
            hashlib.sha256(file.read_bytes()).hexdigest())


def review(w, deep, paths):
    w.wait_for("无法读取原设置")
    reason = ("配置内容不完整（第 1 行，第 26 列）。原文件已保留。" if deep else
              "当前版本无法读取第 2 版配置。请用对应版本打开。")
    w.wait_for(reason)
    w.wait_for("本次将解压 2 项，保留原包，不覆盖已有文件。")
    w.wait_for("取消解压", Access.BUTTON)
    w.wait_for("按默认设置继续", Access.BUTTON)
    labels = [item.name for item in w.ax.snapshot()]
    limits = [s for s in labels if "一键解压每项最多" in s]
    require((len(limits) == 1 and all(word in limits[0] for word in
             ("8 层", "256 个压缩包", "100000 个文件", "20 GiB", "1 GiB")))
            if deep else not limits, "Unexpected fallback limit summary")
    require(set(paths[0].parent.iterdir()) == set(paths), "Started before confirmation")
    w.record.update(fallback_limits=limits, pending=2)


def fixture(exe, root, out, result, *, scenario):
    require(root.resolve().is_relative_to((PROJECT / "evidence").resolve()),
            "Set TEMP/TMP/TMPDIR to an empty workspace evidence scratch directory")
    profile = root / "profile"
    env = environment(profile.resolve(), False, {})
    require(env["QING_ZIP_ISOLATED"] == "1" and Path(env["LOCALAPPDATA"]) == profile / "local"
            and Path(env["TEMP"]) == profile / "temp", "No isolated profile")
    config = profile / "local/qing-zip/native/settings-v1.json"
    config.parent.mkdir(parents=True)
    payload = (b'{"schema":1,"preferences":' if scenario == "corrupt" else
               json.dumps(dict(schema=2 if scenario == "future" else 1,
                               preferences=dict(closeAfter=False))).encode())
    with config.open("xb") as stream:
        stream.write(payload)
    source = root / "ordinary"
    source.mkdir()
    deep = scenario != "future"
    paths = [source / f"资料 {n}.zip" for n in (1, 2)]
    expected = {}
    for n, path in enumerate(paths, 1):
        leaf = f"说明 {n}.txt"
        contents = f"只读输入 {n}".encode()
        members = {leaf: contents}
        if deep:
            members["内层.zip"] = archive({"内页.txt": b"inner"})
        with path.open("xb") as stream:
            stream.write(archive(members))
        if deep:
            expected[path.stem] = {leaf: contents, "内页.txt": b"inner"}
        else:
            expected[leaf] = contents
    before = [identity(p) for p in [*paths, config]]
    args = ["--quick-extract-keep" if deep else "--extract-here", paths[0], *paths]
    result.update(scenario=scenario, mode=args[0], unique_requests=2, arguments=3,
                  settings_hash=before[-1][-1])

    def preserved():
        require(before == [identity(p) for p in [*paths, config]], "Input or settings changed")

    def finished():
        if not deep:
            return same_tree(source, {**expected, **{p.name: p.read_bytes() for p in paths}})
        require(set(source.iterdir()) == {*paths, *(source / name for name in expected)},
                "Deep output folders do not match")
        for folder, files in expected.items():
            outputs = [p for p in (source / folder).rglob("*") if p.is_file()]
            require(len(outputs) == len(files) and {p.name: p.read_bytes() for p in outputs} == files,
                    "Missing or extra deep output")
        return True

    if scenario != "valid":
        with launch(exe, args, profile, out, result, accept_exit=True) as w:
            review(w, deep, paths)
            w.shot("01-cancel", .45)
            require(set(source.iterdir()) == set(paths), "Output appeared while reviewing")
            if deep:
                w.button("取消解压", Access.BUTTON)
            else:
                w.key(wc.VK_ESCAPE)
            until(lambda: not w.app.alive(), "Cancelled request did not exit")
        require(set(source.iterdir()) == set(paths), "Cancellation left output")
        preserved()
        result.update(cancelled="button" if deep else "escape", no_output_before_approval=True)
    with launch(exe, args, profile, out, result) as w:
        if scenario != "valid":
            review(w, deep, paths)
            w.shot("02-continue")
            w.button("按默认设置继续", Access.BUTTON)
        until(finished, "Both reviewed requests did not complete", timeout=20)
        w.wait_for("查看结果", Access.BUTTON)
        w.absent("无法读取原设置")
        w.shot("03-completed")
    finished()
    preserved()
    result.update(completed=2, sources_preserved=True, settings_preserved=True,
                  automatic=scenario == "valid")


if __name__ == "__main__":
    raise SystemExit(main({name: partial(fixture, scenario=name)
                           for name in ("corrupt", "future", "valid")}))
