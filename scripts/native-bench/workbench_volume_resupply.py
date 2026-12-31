"""Recover a generated .7z.001 set with a missing middle part, in a private job.

Only regular files in an empty worktree fixture. No split ZIP view, real shell
interaction, system input, clipboard, external readers, recycling or credentials.
"""
from __future__ import annotations

import hashlib
import random
import time

import win32con as wc

from creation_controls import begin, choose, current, number, seed
from workbench import Access, ROOT, launch, main, require, same_tree, until


MIB = 1 << 20


def put(path, data):
    with path.open("xb") as stream:
        stream.write(data)


def identity(path):
    stat = path.stat()
    return [stat.st_ino, stat.st_mtime_ns, hashlib.sha256(path.read_bytes()).hexdigest()]


def append_child(w, label, child):
    w.button(label, Access.EDIT)
    until(lambda: w.wait_for(label, Access.EDIT).focus, "Missing input focus: " + label)
    w.input.key(wc.VK_END)
    w.input.text("\\" + child)
    w.key(wc.VK_END)


def create_set(exe, root, out, result):
    require(root.name.startswith("qing-native-") and root.resolve() == root
            and root.is_relative_to((ROOT / "evidence").resolve()) and not any(root.iterdir()),
            "Expected an empty private worktree evidence fixture")
    profile, creation = root / "profile", root / "generator"
    incomplete = root / "incoming"
    full = incomplete / "complete"
    full.mkdir(parents=True)
    original = full / "report.txt"
    payload = random.Random(57122).randbytes(2 * MIB + 113_017)
    put(original, payload)
    original_state = identity(original)
    parts = [full / f"{original.name}.7z.{i:03d}" for i in range(1, 4)]
    seed(creation, openAfter=False, closeAfter=False, reduceMotion=True)
    with launch(exe, ["--compress-files", original], creation, out, result) as w:
        begin(w, shell=True)
        if current(w, "格式") != "7Z":
            choose(w, "格式", "7Z")
        number(w, "分卷大小", 1)
        w.button("开始压缩", Access.BUTTON)
        w.wait_for("按计划创建", Access.BUTTON)
        w.wait_for("每卷上限  1 MiB")
        w.wait_for(parts[0].name, Access.ENTRY)
        w.button("按计划创建", Access.BUTTON)
        w.ax.find("查看结果", timeout=40)
        w.shot("01-private-set")
    require(set(full.iterdir()) == {original, *parts} and identity(original) == original_state,
            "Expected one original and three generated volumes")
    sizes = [p.stat().st_size for p in parts]
    require(sizes[:2] == [MIB, MIB] and 0 < sizes[2] < MIB, "Unexpected volume boundaries")

    return profile, incomplete, full, original, parts, sizes, payload


def supply_7z(exe, root, out, result):
    profile, incomplete, full, original, parts, sizes, payload = create_set(exe, root, out, result)
    # No file is removed. Both visible input parts and all three complete
    # copies stay in place and are checked again after the retry.
    provided = [incomplete / part.name for part in (parts[0], parts[2])]
    for path, part in zip(provided, (parts[0], parts[2])):
        put(path, part.read_bytes())
    destination = incomplete / "resumed"
    output = destination / original.name
    output.mkdir(parents=True)
    old = output / original.name
    sentinel = b"keep the existing report"
    put(old, sentinel)
    new_file = output / "report (1).txt"
    protected = [original, *parts, *provided, old]
    before = {p.relative_to(root).as_posix(): identity(p) for p in protected}

    def intact():
        require({p.relative_to(root).as_posix(): identity(p) for p in protected} == before,
                "An original, a volume or the old destination changed")
        require(set(incomplete.iterdir()) == {full, destination, *provided}
                and set(full.iterdir()) == {original, *parts},
                "Unexpected output beside the source or in the supplied set")

    seed(profile, sameFolder=True, overwrite="rename", reduceMotion=True,
         deepExtract=False, openAfter=False, closeAfter=False)
    with launch(exe, ["--smart-extract", provided[0]], profile, out, result) as w:
        w.wait_for("补齐分卷…", Access.BUTTON)
        scale = w.input.scale
        w.input.resize(round(860 * scale), round(950 * scale))
        time.sleep(.18)
        w.wait_for("重试位置", Access.EDIT)
        until(lambda: any(parts[1].name in i.name for i in w.ax.snapshot()),
              "The missing middle volume was not named")
        w.shot("02-incomplete")
        intact()
        append_child(w, "重试位置", destination.name)
        w.button("补齐分卷…", Access.BUTTON)
        w.wait_for("补齐分卷")
        w.wait_for("入口文件  " + parts[0].name)
        append_child(w, "分卷文件夹", full.name)
        w.shot("03-supplied")
        w.button("重新检查", Access.BUTTON)
        w.wait_for("已重新核对分卷")
        w.wait_for("压缩包  " + str(parts[0]))
        w.wait_for("预计位置  " + str(output))
        w.wait_for("解压范围  整个压缩包")
        w.wait_for("同名文件  为新文件改名")
        w.wait_for("开始解压", Access.BUTTON)
        w.shot("04-confirm")
        intact()
        same_tree(destination, {f"{original.name}/{old.name}": sentinel})
        w.button("开始解压", Access.BUTTON)
        until(lambda: new_file.is_file() and new_file.stat().st_size == len(payload),
              "Missing renamed payload in the chosen target", 40)
        w.wait_for("查看结果")
        w.shot("05-finished")
    intact()
    same_tree(destination, {f"{original.name}/{old.name}": sentinel,
                            f"{original.name}/{new_file.name}": payload})
    result.update(format="7z", missing=parts[1].name, volume_bytes=sizes, source_state=before,
                  complete_set_reviewed=True, no_write_before_confirmation=True,
                  whole_archive=True, renamed_bytes=len(payload), chosen_target=True)


def open_set(later):
    def check(exe, root, out, result):
        profile, incoming, complete, original, parts, sizes, _ = create_set(exe, root, out, result)
        indices = (1,) if later else (0, 2)
        provided = [incoming / parts[i].name for i in indices]
        for path, index in zip(provided, indices):
            put(path, parts[index].read_bytes())
        protected = [original, *parts, *provided]
        before = {p.relative_to(root).as_posix(): identity(p) for p in protected}

        def intact():
            require({p.relative_to(root).as_posix(): identity(p) for p in protected} == before,
                    "Original content or volume metadata changed")
            require(set(incoming.iterdir()) == {complete, *provided}
                    and set(complete.iterdir()) == {original, *parts}, "Unexpected output during list")

        seed(profile, reduceMotion=True, openAfter=False, closeAfter=False)
        with launch(exe, [provided[0]], profile, out, result) as w:
            w.wait_for("补齐分卷…", Access.BUTTON)
            required = parts[0 if later else 1].name
            until(lambda: any(f"缺少分卷“{required}”" in n.name
                              for n in w.ax.snapshot()), "Expected a specific volume hint")
            w.absent("修复 ZIP…")
            w.absent(original.name)
            w.shot("02-incomplete")
            w.button("补齐分卷…", Access.BUTTON)
            w.wait_for("入口文件  " + parts[0].name)
            append_child(w, "分卷文件夹", complete.name)
            w.wait_for("打开首卷", Access.BUTTON)
            w.shot("03-folder")
            intact()
            w.button("打开首卷", Access.BUTTON)
            w.wait_for(parts[0].name, Access.TAB)
            w.wait_for(original.name, Access.ENTRY)
            w.absent("补齐分卷…")
            w.shot("04-listed")
            w.button("检查", Access.BUTTON)
            w.button("任务", Access.BUTTON)
            until(lambda: any("检查完整性" in i.name and "已完成" in i.name
                              for i in w.ax.snapshot()), "Full set not verified", timeout=35)
            label = "详情  ·  检查完整性  ·  " + parts[0].name
            buttons = [i.name for i in w.ax.snapshot()
                       if i.role == Access.BUTTON and i.name in ("详情", label)]
            require(len(buttons) == 1, "Could not identify integrity details")
            w.button(buttons[0], Access.BUTTON)
            w.wait_for("完整性检查通过。")
            w.shot("05-verified")
        intact()
        result.update(format="7z", entry=provided[0].name, required=required,
                      listed=parts[0].name, volume_bytes=sizes, source_state=before,
                      complete_archive_tested=True, extraction_started=False)

    return check


if __name__ == "__main__":
    raise SystemExit(main({"supply_7z": supply_7z, "open_later": open_set(True),
                           "open_gap": open_set(False)}))
