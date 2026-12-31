"""A paused job must not interrupt a different active tab.

Use only with the existing native-bench private desktop and a disposable
worktree TEMP. No Shell actions, passwords, deletion or clipboard input.
"""
import time
import zipfile

from creation_controls import seed
from workbench import Access, ROOT, TEXT, Window, archive, launch, main, require, same_archive, until
from workbench_deep_records import ACTIVE, CONTINUE, END, LOCATION, SKIP
from workbench_deep_session import reach
from workbench_many_results import put, stamps, tall


FIND = "搜索名称或路径"
LABEL = "深度解压  ·  work.zip"
FINAL = LABEL + "  ·  需处理"
PENDING = "待处理  second.zip"


def search(exe, root, out, result):
    require(root.name.startswith("qing-native-") and str(root).isascii()
            and root.resolve(strict=True) == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Expected a new private worktree TEMP")
    sample, other, profile, stages = root/"work.zip", root/"browse.zip", root/"profile", root/"staged"
    stages.mkdir()
    seed(profile, sameFolder=True, deepExtract=True, overwrite="rename", reduceMotion=True,
         openAfter=False, closeAfter=False,
         deepLimits=dict(depth=1, recovery_directory=str(stages)))
    peer = {"alpha.txt": TEXT, "beta.txt": b"other document"}
    put(other, archive(peer))
    inner = archive({"inside.txt": b"second level"})
    # Keep the root viewport tiny while the engine processes regular files.
    # Wait for a real active status *after* switching. A fast finish is inconclusive.
    count = 7000 if Window.functional_delay >= .1 else 3000
    with zipfile.ZipFile(sample, "x", zipfile.ZIP_DEFLATED) as z:
        z.writestr("peer.txt", TEXT)
        for n in range(count):
            z.writestr(f"payload/{n:05}.txt", str(n).encode("ascii"))
        z.writestr("second.zip", inner)
    before = stamps([sample, other])
    result.update(ordinary_files=count, sources_before=before)
    with launch(exe, [sample, other], profile, out, result) as w:
        w.app.check(w.hwnd)
        require(w.app.exe == exe.resolve() and w.app.profile == profile.resolve()
                and w.record["desktop"].startswith("QzBench") and not w.record["webview_instrumented"]
                and (profile / ".qing-bench").read_bytes() == b"isolated-v1",
                "Private native workbench not confirmed")
        w.wait_for(other.name, Access.TAB)
        tall(w, 1080)
        w.button(sample.name, Access.TAB)
        w.wait_for("peer.txt", Access.ENTRY)
        w.button("深度解压", Access.BUTTON)
        w.button(other.name, Access.TAB)
        w.wait_for("alpha.txt", Access.ENTRY)
        w.button(FIND, Access.EDIT)
        until(lambda: w.wait_for(FIND, Access.EDIT).focus, "Search field did not gain focus")
        w.input.text("alp")
        w.wait_for("alpha.txt", Access.ENTRY)
        w.absent("beta.txt")

        def has_target(nodes):
            return (any(n.name == FIND and n.role == Access.EDIT and n.focus for n in nodes)
                    and any(n.name == "alpha.txt" and n.role == Access.ENTRY for n in nodes)
                    and not any(n.name == "beta.txt" and n.role == Access.ENTRY for n in nodes))

        def status(nodes):
            return [n.name for n in nodes if n.name.startswith(LABEL + "  ·  ")]

        first = w.ax.snapshot()
        first_labels = status(first)
        active = any(s.endswith(("进行中", "%")) for s in first_labels)
        result.update(while_running=active, observed_initial=first_labels,
                      target_initial=has_target(first))
        w.shot("01-context", 0)

        def paused():
            rows = w.ax.snapshot()
            return any(n.name == CONTINUE for n in rows) or FINAL in status(rows)

        until(paused, "No pending result or manually reachable task", timeout=60)
        time.sleep(max(.25, 2*w.functional_delay))
        rows = w.ax.snapshot()
        opened = any(n.name in (ACTIVE, PENDING, CONTINUE) for n in rows)
        survived = has_target(rows) and not opened
        result.update(opened_automatically=opened, target_preserved=survived, final_labels=status(rows))
        w.shot("02-paused")
        if not opened:
            w.button("任务", Access.BUTTON)
            choices = {"详情", "详情  ·  " + LABEL}
            def available():
                return [n.name for n in w.ax.snapshot() if n.role == Access.BUTTON and n.name in choices]
            until(lambda: len(available()) == 1, "Need a single unambiguous detail action")
            action, = available()
            w.button(action, Access.BUTTON)
        w.wait_for(PENDING)
        w.wait_for(CONTINUE, Access.BUTTON)
        stage, = stages.glob("deep-*")
        w.wait_for("恢复目录  " + str(stage))
        w.shot("03-review")
        reach(w, END, Access.BUTTON)
        w.wait_for("保留原压缩包和恢复目录。会话结束后无法再从此节点继续。")
        w.button(END, Access.BUTTON)
        w.wait_for("会话已结束；原压缩包和恢复目录已保留。")
        w.wait_for(LOCATION, Access.BUTTON)
        w.absent(CONTINUE)
        w.absent(SKIP)
    require(stamps([sample, other]) == before and set(root.iterdir()) == {sample, other, profile, stages},
            "Changed an archive or unexpectedly published")
    same_archive(other, peer)
    require(any(p.read_bytes() == inner for p in stage.rglob("second.zip")),
            "Verified inner archive no longer present after ending session")
    result.update(archives_and_recovery_preserved=True)
    require(active and result["target_initial"], "Inconclusive timing: no simultaneous task and target")
    require(survived, "Late deep result interrupted a different tab")


if __name__ == "__main__":
    raise SystemExit(main({"search": search}))
