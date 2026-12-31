"""Private, ordinary ZIPs and 7z parts. No Shell calls, clipboard, recycling or credentials."""
from __future__ import annotations

import subprocess
import tempfile
from pathlib import Path

from host import environment
from native_images import release_cli
from workbench import Access, launch, main, require, same_tree, until
from workbench_batch import batch, generate, unchanged
from workbench_batch_resume import journal


def root_limit(exe, root, out, result):
    originals = generate(root, 3)
    expected = [str(path) for path in originals]
    recovery = root / "staged"
    targets = [root / path.stem for path in originals]

    with launch(exe, [], root / "profile", out, result) as w, batch(w) as b:
        for path in originals:
            b.add(path)
        b.button("深度解压")
        b.button("资源上限")
        b.wait_for("压缩包数", Access.EDIT)
        b.field("恢复目录", recovery)
        for ceiling in (1, 2, 8):
            b.field("压缩包数", ceiling, 6)
            b.button("完成")
            b.wait_for("开始解压")
            until(lambda: [r.splitlines()[0].rstrip() for r in b.rows()] == expected,
                  "Archive selection or order changed after a limit review")
            b.shot(f"0{ceiling}-draft")
            b.button("开始解压")
            if ceiling == 8:
                break
            notice = (f"外层压缩包共 3 个，超过上限 {ceiling}。"
                      "请将“资源上限”中的“压缩包数”提高到至少 3，或分批处理。")
            b.wait_for(notice, Access.STATUS)
            until(lambda: any(i.role == Access.EDIT and i.name == "压缩包数" and i.focus
                              for i in b.ax.snapshot()), "Archive limit did not receive focus")
            b.absent("结束会话")
            b.absent("新批次")
            require(not recovery.exists(), "A rejected draft created a recovery directory")
            require(not any(path.exists() for path in targets), "Early output on limit rejection")
            unchanged(result, originals)
            b.shot(f"0{ceiling}-rejected")

        b.wait_for("新批次")
        until(lambda: any(i.name.startswith("已完成    3 个压缩包  ·  已保存 3 个文件  ·  1 层")
                          for i in b.ax.snapshot()), "Expected three complete root archives")
        rows = b.rows()
        outputs = [r.splitlines()[0] for r in rows if r.startswith("输出目录  ")]
        require(sorted(outputs) == sorted(f"输出目录  {p}" for p in targets),
                f"Unexpected output directories {outputs}")
        require(not any(r.startswith("待处理") for r in rows), "Unexpected pending archives")
        require(recovery.is_dir(), "Custom recovery path lost after returning to draft")
        b.shot("09-complete")

    for i, path in enumerate(originals):
        same_tree(root / path.stem, {path.stem + ".txt": bytes([65 + i]) * (30 + i)})
    unchanged(result, originals)
    result.update(rejected_limits=[1, 2], accepted_limit=8, sources_retained=True,
                  before_dispatch=True, limit_focus=True, verified=3)


def volume_family(exe, root, out, result):
    require(root.parent == Path(tempfile.gettempdir()).resolve() and root.name.startswith("qing-native-")
            and not any(root.iterdir()), "Expected a fresh benchmark directory")
    content = bytes(n % 251 for n in range(16384))
    source = root / "payload.bin"
    source.write_bytes(content)
    build = subprocess.run(
        [release_cli(exe), "create", root / "split.7z", source,
         "--format", "7z", "--method", "Copy", "--volume", "4096"],
        capture_output=True, timeout=40, creationflags=subprocess.CREATE_NO_WINDOW,
        env=environment(root / "builder", False, {}), cwd=root)
    require(build.returncode == 0, f"Split archive creation failed {build.stderr[-250:]!r}")
    parts = sorted(root.glob("split.7z.*"))
    require(len(parts) >= 2 and [p.suffix for p in parts[:2]] == [".001", ".002"],
            f"Expected contiguous split 7z parts {parts}")
    originals = {p: p.read_bytes() for p in parts}
    with launch(exe, [], root / "profile", out, result) as w, batch(w) as b:
        b.add(parts[1])
        b.add(parts[0])
        b.button("深度解压")
        b.button("资源上限")
        b.wait_for("压缩包数", Access.EDIT)
        b.field("压缩包数", 1, 6)
        b.button("完成")
        b.wait_for("开始解压")
        require(len(b.rows()) == 2, "Expected both volume rows before dispatch")
        b.shot("01-draft")
        b.button("开始解压")
        b.wait_for("新批次")
        b.shot("02-complete")
        until(lambda: any(i.name.startswith("已完成    1 个压缩包  ·  已保存 1 个文件  ·  1 层")
                          for i in b.ax.snapshot()), f"One root expected {b.rows()}")
        outputs = [r.splitlines()[0] for r in b.rows() if r.startswith("输出目录  ")]
        require(outputs == [f"输出目录  {root / 'split'}"], f"Unexpected outputs {outputs}")
    same_tree(root / "split", {source.name: content})
    require(source.read_bytes() == content, "Builder input changed")
    unchanged(result, originals)
    result.update(parts=len(parts), order=[2, 1], accepted_limit=1, verified=1)


def occupied(exe, root, out, result):
    originals = generate(root, 1)
    taken, recovery = root / "taken", root / "staged"
    taken.write_bytes(b"occupied")
    stamp = taken.stat().st_mtime_ns
    profile = root / "profile"
    with launch(exe, [], profile, out, result) as w, batch(w) as b:
        b.add(next(iter(originals)))
        b.button("深度解压")
        b.button("资源上限")
        b.wait_for("恢复目录", Access.EDIT)
        b.field("恢复目录", taken)
        b.button("完成")
        b.wait_for("开始解压")
        b.button("开始解压")
        b.wait_for("恢复目录指向现有文件。请选择文件夹，或输入新文件夹的完整路径。", Access.STATUS)
        until(lambda: [i.name for i in b.ax.snapshot() if i.role == Access.EDIT and i.focus]
              == ["恢复目录"], "Recovery field did not receive exclusive edit focus")
        b.absent("结束会话")
        b.absent("新批次")
        require(not (root / "alpha").exists() and not journal(profile).exists(),
                "A rejected draft created output or a recovery journal")
        unchanged(result, originals)
        b.shot("01-rejected")
        b.field("恢复目录", recovery, len(str(taken)) + 2)
        b.button("完成")
        b.wait_for("开始解压")
        require(any(str(root / "alpha.zip") in row for row in b.rows()), "Original draft lost")
        b.button("开始解压")
        b.wait_for("新批次")
        b.shot("02-complete")
    same_tree(root / "alpha", {"alpha.txt": b"A" * 30})
    require(recovery.is_dir(), "Corrected path was not used")
    require(taken.read_bytes() == b"occupied" and taken.stat().st_mtime_ns == stamp,
            "The pre-existing file changed")
    unchanged(result, originals)
    result.update(recovery_focus=True, before_dispatch=True, taken_preserved=True, verified=1)


if __name__ == "__main__":
    raise SystemExit(main({"root_limit": root_limit, "volume_family": volume_family,
                           "occupied": occupied}))
