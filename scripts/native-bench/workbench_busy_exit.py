"""Close requests while private ordinary extraction jobs are still busy.

Only generated ZIPs, private batch journals and a temporary recovery tree.
No real shell, deletion of inputs, or cancellation outside the private job.
"""
import win32gui

from creation_controls import seed
from workbench import Access, ROOT, Window, archive, launch, main, require, same_tree, until
from workbench_batch import batch, generate, unchanged
from workbench_batch_resume import journal, resume, start
from workbench_deep_exit import LEAVE, RETURN, RESUME, TITLE
from workbench_parallel import running_pack, verify
from workbench_sessions import close_window


def isolated(root):
    require(root.name.startswith("qing-native-") and root.resolve() == root
            and root.is_relative_to((ROOT/"evidence").resolve()) and not any(root.iterdir()),
            "Use a new private worktree evidence directory")


def batch_busy(exe, root, out, result):
    isolated(root)
    profile = root / "profile"
    originals = generate(root, 3)
    first = next(iter(originals))
    n = 8500 if Window.functional_delay >= .1 else 3800
    members = {f"item-{i:05d}.txt": (f"ordinary {i}\n"*8).encode() for i in range(n)}
    originals[first] = archive(members)
    first.write_bytes(originals[first])
    with launch(exe, [], profile, out, result) as w:
        with batch(w) as b:
            start(b, originals, profile)
            close_window(b)
            b.wait_for("任务正在运行。请先停止或取消当前操作。", Access.STATUS)
            b.wait_for("完成当前项后停止", Access.BUTTON)
            b.shot("01-blocked", 0)
            b.button("完成当前项后停止", Access.BUTTON)
            b.wait_for("继续 2 项", Access.BUTTON)
            require(not (root/"2-beta").exists() and not (root/"3-gamma").exists(),
                    "A pending archive was admitted before confirmation")
            b.shot("02-stopped")
            saved = journal(profile).read_bytes()
        require(journal(profile).read_bytes() == saved, "Closing changed the waiting batch")
        same_tree(root/"1-alpha", members)
    with launch(exe, [], profile, out, result) as w, batch(w) as b:
        resume(b, profile, root, interrupted=False)
    same_tree(root/"1-alpha", members)
    unchanged(result, originals)
    result.update(stopped_after=1, tail=2, first_files=n)


def deep_cancel(exe, root, out, result):
    isolated(root)
    profile, stage_base = root/"profile", root/"staged"
    stage_base.mkdir()
    seed(profile, sameFolder=True, deepExtract=True, overwrite="rename", reduceMotion=True,
         openAfter=False, closeAfter=False,
         deepLimits=dict(depth=3, recovery_directory=str(stage_base)))
    fixture = running_pack(root, "ordinary", 6100, 10500)
    sample, count, original = fixture
    with launch(exe, ["--quick-extract-keep", sample], profile, out, result) as w:
        w.functional_delay = 0
        # The engine has admitted this session. No report has been issued.
        until(lambda: len(list(stage_base.glob("deep-*/恢复说明.txt"))) == 1,
              "No private recovery area", 15)
        stage, = stage_base.glob("deep-*")
        close_window(w)
        w.wait_for("取消任务并退出", Access.BUTTON)
        w.absent(LEAVE)
        w.shot("01-running", 0)
        w.button("取消任务并退出", Access.BUTTON)
        # The last worker now returns a resumable cancellation snapshot.
        until(lambda: any(i.name == TITLE for i in w.ax.snapshot()),
              "Closing lost the newly paused session", 60)
        w.wait_for(LEAVE, Access.BUTTON)
        w.wait_for("恢复目录  " + str(stage))
        w.shot("02-late-pause")
        w.button(RETURN, Access.BUTTON)
        w.absent(LEAVE)
        w.button("详情", Access.BUTTON)
        w.wait_for(RESUME, Access.BUTTON)
        w.wait_for("恢复目录  " + str(stage))
        w.shot("03-resumable")
        require(not sample.with_suffix("").exists(), "Cancellation missed decode")
        w.button(RESUME, Access.BUTTON)
        until(lambda: any(i.name == "查看结果" for i in w.ax.snapshot()),
              "Interrupted workflow did not resume", 120)
        w.shot("04-finished")
        require(win32gui.IsWindow(w.hwnd) and w.app.alive(), "The old exit intent survived")
    require(verify(fixture) == count and not stage.exists(), "Incomplete resumption")
    result.update(verified=count, source_sha256=original, close_cancelled=True)


if __name__ == "__main__":
    raise SystemExit(main({"batch_busy": batch_busy, "deep_cancel": deep_cancel}))
