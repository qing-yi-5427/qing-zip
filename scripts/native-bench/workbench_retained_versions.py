"""Private desktop, synthetic legacy recovery index, regular files only.

Run with --exe and a fresh --out, in the usual isolated native-bench TEMP.
No editor, Explorer, removable data, nested workspaces, global clipboard or setup.
"""
from datetime import datetime
from hashlib import sha256
import json
import os
from pathlib import Path

import win32con as wc

from host import environment
from workbench import Access, ROOT, archive, launch, main, require, until


MEMBER = "report.txt"
SAVE = "保存副本"
REVIEW = "另存所选副本"


def versions(exe, root, out, result):
    require(root.name.startswith("qing-native-") and str(root).isascii()
            and root.resolve(strict=True) == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()),
            "Expected private ASCII temporary directory")
    profile = root / "profile"
    env = environment(profile, False, None)
    require(Path(env["LOCALAPPDATA"]).resolve() == profile / "local"
            and env["QING_ZIP_ISOLATED"] == "1", "No isolated profile")
    edits = profile / "local/qing-zip/EditedFiles"
    edits.mkdir(parents=True)
    sample = root / "outside.zip"
    source = archive({MEMBER: b"original file"})
    sample.write_bytes(source)
    rows, records, expected = [], [], {}
    epoch = 1_710_000_000
    # Newest modification was indexed first. Two earlier records tie on
    # name, byte length and timestamp, but have distinct original contents.
    for name, number, data, stamp in [
        ("latest", 3, b"latest", epoch + 60),
        ("oldest", 1, b"one", epoch),
        ("middle", 2, b"two", epoch),
    ]:
        path = edits / name / MEMBER
        path.parent.mkdir()
        path.write_bytes(data)
        os.utime(path, times=(stamp, stamp))
        records.append(dict(path=str(path), parent=str(sample), member=MEMBER))
        expected[path] = (data, path.stat().st_mtime_ns)
        time = datetime.fromtimestamp(stamp).strftime("%Y-%m-%d %H:%M:%S")
        rows.append(f"副本 {number}   ·   {time}   ·   {len(data)} B   ·   {sample} › {MEMBER}")
    index = edits / "index.json"
    legacy = json.dumps(records, ensure_ascii=False).encode("utf8")
    index.write_bytes(legacy)
    fresh = root / "export"
    fresh.mkdir()
    output = fresh / MEMBER
    latest, oldest, middle = rows
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for(MEMBER, Access.ENTRY)
        w.key(wc.VK_F10)
        w.button("编辑中的文件", Access.MENU)
        w.button("查找已保留的编辑副本", Access.BUTTON)
        w.wait_for(REVIEW, Access.BUTTON)
        w.wait_for("打开所在位置", Access.BUTTON)
        shown = [w.wait_for(name, Access.ENTRY) for name in (latest, middle, oldest)]
        require(shown[0].rect[1] < shown[1].rect[1] < shown[2].rect[1],
                "Wrong modification or registration order")
        w.shot("01-latest")

        def review(version):
            w.button(REVIEW, Access.BUTTON)
            w.wait_for(SAVE, Access.BUTTON)
            w.wait_for("保留的副本  " + MEMBER)
            w.wait_for("所选版本  " + version)
            require(w.wait_for("保存位置", Access.EDIT).focus, "Missing destination focus")

        review(latest)
        w.shot("02-default")
        w.key(wc.VK_ESCAPE)
        w.wait_for(REVIEW, Access.BUTTON)
        require(not output.exists(), "Cancellation created output")
        w.key(wc.VK_DOWN)
        review(middle)
        w.shot("03-middle")
        w.key(wc.VK_ESCAPE)
        w.wait_for(REVIEW, Access.BUTTON)
        w.button(oldest, Access.ENTRY)
        review(oldest)
        w.shot("04-older")
        w.input.text(str(fresh))
        w.button(SAVE, Access.BUTTON)
        until(lambda: output.is_file() and output.read_bytes() == b"one",
              "Exported the wrong version")
        w.absent(SAVE)
        w.wait_for(MEMBER, Access.ENTRY)
        w.shot("05-saved")
    require(index.read_bytes() == legacy and sample.read_bytes() == source,
            "Old index or source archive was modified")
    for path, (data, modified) in expected.items():
        require((path.read_bytes(), path.stat().st_mtime_ns) == (data, modified),
                "Retained copy changed after export")
    require(list(fresh.iterdir()) == [output], "Unexpected export")
    result.update(versions=3, newest_default=True, same_second_same_size=True,
                  retained_and_archive_unchanged=True, legacy_index_unchanged=True,
                  exported_sha256=sha256(output.read_bytes()).hexdigest())


if __name__ == "__main__":
    raise SystemExit(main({"versions": versions}))
