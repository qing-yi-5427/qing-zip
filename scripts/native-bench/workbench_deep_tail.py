"""Expand four small inner ZIPs after raising the archive budget.
Run only on the existing isolated native-bench host with disposable TEMP.
"""

import win32con as wc

from creation_controls import seed
from workbench import Access, ROOT, archive, launch, main, require, same_archive, until
from workbench_deep_records import CONTINUE
from workbench_deep_session import reach
from workbench_many_results import put, stamps, tall


def tail(exe, root, out, result):
    require(root.name.startswith("qing-native-") and root.resolve(strict=True) == root
            and root.is_relative_to((ROOT / "evidence").resolve()) and not any(root.iterdir()),
            "Expected a fresh private worktree TEMP")
    source, profile, stage = root/"set.zip", root/"profile", root/"staged"
    stage.mkdir()
    seed(profile, sameFolder=True, deepExtract=True, overwrite="rename", reduceMotion=True,
         openAfter=False, closeAfter=False,
         deepLimits=dict(archives=1, depth=8, recovery_directory=str(stage)))
    members = {f"payload{i}.txt": f"unique {i}".encode("ascii") for i in range(4)}
    parts = {f"part{i}.zip": archive({name: data}) for i, (name, data) in enumerate(members.items())}
    put(source, archive(parts))
    before = stamps([source])
    dest = root/"set"

    def files():
        return [p for p in dest.rglob("*") if p.is_file()]

    with launch(exe, [source], profile, out, result) as w:
        w.app.check(w.hwnd)
        require(w.app.exe == exe.resolve() and w.app.profile == profile.resolve()
                and w.record["desktop"].startswith("QzBench")
                and not w.record["webview_instrumented"]
                and (profile / ".qing-bench").read_bytes() == b"isolated-v1",
                "Private native workbench not confirmed")
        tall(w, 1040)
        w.wait_for("part0.zip", Access.ENTRY)
        w.button("深度解压", Access.BUTTON)
        w.wait_for(CONTINUE, Access.BUTTON)
        until(lambda: any("已达到压缩包数量限制" in n.name for n in w.ax.snapshot()),
              "Expected an archive count pause")
        until(lambda: any("还有 3 个文件尚未检查" in n.name for n in w.ax.snapshot()),
              "Missing or misleading count of unscanned files")
        require(not dest.exists() and stamps([source]) == before, "Unexpected early publication")
        w.shot("01-paused")
        reach(w, "调整解压限制")
        reach(w, "压缩包数", Access.EDIT)
        require(w.wait_for("压缩包数", Access.EDIT).focus, "Budget field not focused")
        w.input.key(wc.VK_END)
        for _ in range(6):
            w.input.key(wc.VK_BACK)
        w.input.text("8")
        w.key(wc.VK_END)
        w.button(CONTINUE, Access.BUTTON)
        until(lambda: len(files()) >= 4, "Did not publish four results", timeout=30)
        w.absent(CONTINUE)
        w.shot("02-after-resume")
        result["status_lines"] = [row.name for row in w.ax.snapshot()
                                  if "需处理" in row.name or "部分完成" in row.name
                                  or "未展开" in row.name or "尚未检查" in row.name]
    require(stamps([source]) == before and set(root.iterdir()) == {source, profile, stage, dest},
            "Original changed or unexpected output")
    same_archive(source, parts)
    actual = {p.name: p.read_bytes() for p in files()}
    require(len(files()) == len(actual) == 4, "Duplicate or omitted publication")
    remaining = sorted(set(actual).intersection(parts))
    expanded = sorted(set(actual).intersection(members))
    require(all(k in (parts | members) and v == (parts | members)[k] for k, v in actual.items()),
            "Recovered bytes differ from inputs")
    require(all((f"part{i}.zip" in actual) != (f"payload{i}.txt" in actual) for i in range(4)),
            "Missing or double-counted nested archive")
    result.update(original_unchanged=True, delivered_intact=True, retained=remaining,
                  expanded=expanded, initial_budget=1, raised_budget=8)
    require(not result["status_lines"], "Resumed work still reported a partial delivery")
    require(actual == members, "Higher budget did not resume the unscanned archive tail")


if __name__ == "__main__":
    raise SystemExit(main({"tail": tail}))
