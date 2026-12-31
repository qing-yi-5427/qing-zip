"""Last-window exit must account for single paused deep sessions.

Generate ordinary two-level ZIPs inside an isolated evidence directory.
Verify return, completion, retained files and recovery after a clean relaunch.
No shell, recycling or recovery-folder modifications are performed.
"""
from functools import partial

import win32con as wc

from creation_controls import seed
from workbench import Access, ROOT, archive, launch, main, require, same_archive, until
from workbench_batch_deep import marks
from workbench_deep_session import adjust
from workbench_many_results import put, stamps
from workbench_sessions import close_window


LEAVE = "保留恢复目录并退出"
TITLE = "深度解压尚未结束"
RETURN = "返回"
RESUME = "继续或重新保存"
PENDING = "待处理  second.zip"


def review(w, sample, stage, number):
    close_window(w)
    w.wait_for(TITLE)
    w.wait_for(LEAVE, Access.BUTTON)
    w.wait_for(RETURN, Access.BUTTON)
    w.wait_for("压缩包  " + str(sample))
    w.wait_for("恢复目录  " + str(stage))
    w.wait_for("还有 1 项深度解压可以继续。退出后，无法再从当前步骤继续解压或重新保存。")
    w.absent(RESUME)
    w.shot(number)


def exercise(quick, keep, exe, root, out, result):
    require(root.name.startswith("qing-native-") and root.resolve() == root
            and root.is_relative_to((ROOT / "evidence").resolve()) and not any(root.iterdir()),
            "Use a new private worktree evidence directory")
    sample, profile, stage_base = root/"nested.zip", root/"profile", root/"staged"
    stage_base.mkdir()
    seed(profile, sameFolder=True, deepExtract=True, overwrite="rename", reduceMotion=True,
         openAfter=False, closeAfter=False,
         deepLimits=dict(depth=1, recovery_directory=str(stage_base)))
    payload = b"ordinary payload\n" * 321
    contents = {"second.zip": archive({"final.txt": payload}), "peer.txt": b"other"}
    put(sample, archive(contents))
    before = stamps([sample])
    args = ["--quick-extract-keep", sample] if quick else [sample]
    with launch(exe, args, profile, out, result, accept_exit=keep) as w:
        if not quick:
            w.wait_for("peer.txt", Access.ENTRY)
            w.button("深度解压", Access.BUTTON)
        w.wait_for(PENDING)
        w.wait_for(RESUME, Access.BUTTON)
        stages = list(stage_base.glob("deep-*"))
        require(len(stages) == 1 and stages[0].is_dir(), "Expected one recovery directory")
        stage = stages[0]
        review(w, sample, stage, "01-first")
        close_window(w)
        w.wait_for(LEAVE, Access.BUTTON)
        w.key(wc.VK_RETURN)
        w.wait_for(TITLE)
        if quick:
            w.button(RETURN, Access.BUTTON)
        else:
            w.key(wc.VK_ESCAPE)
        w.absent(TITLE)
        w.wait_for(PENDING)
        w.wait_for(RESUME, Access.BUTTON)
        w.shot("02-returned")
        require(stamps([sample]) == before and not (root/"nested").exists(),
                "Closing or returning published files")
        if keep:
            w.key(wc.VK_ESCAPE)
            w.absent(PENDING)
            review(w, sample, stage, "03-exit")
            w.button(LEAVE, Access.BUTTON)
            until(lambda: not w.app.alive(), "Confirmed exit did not finish", 30)
        else:
            adjust(w, 2)
            # The sibling keeps the parent from collapsing into the inner tree.
            until(lambda: (root/"nested/second/final.txt").is_file(), "Missing nested payload", 30)
            w.absent(RESUME)
            w.shot("03-finished")
    if keep:
        with launch(exe, [], profile, out, result) as w:
            w.button("工具箱")
            w.button("恢复目录")
            w.wait_for("查看恢复目录")
            until(lambda: len(marks(w)) == 1 and str(stage) in marks(w)[0],
                  "The retained directory is missing after restart")
            w.shot("04-retained")
            w.key(wc.VK_ESCAPE)
        require(not (root/"nested").exists(), "Exit unexpectedly published the archive")
        for name, data in contents.items():
            require(any(p.read_bytes() == data for p in stage.rglob(name)),
                    f"Missing retained file {name}")
    else:
        restored = {p.relative_to(root/"nested").as_posix(): p.read_bytes()
                    for p in (root/"nested").rglob("*") if p.is_file()}
        require(restored == {"peer.txt": contents["peer.txt"], "second/final.txt": payload},
                "Unexpected resumed files")
        require(not stage.exists(), "Completed workspace was not retired")
    same_archive(sample, contents)
    require(stamps([sample]) == before, "Source identity or bytes changed")
    result.update(quick=quick, restarted=keep, resumed=not keep, source=before,
                  preserved=list(contents), repeated_close=True)


if __name__ == "__main__":
    raise SystemExit(main({"quick_resume": partial(exercise, True, False),
                           "quick_exit": partial(exercise, True, True),
                           "main_resume": partial(exercise, False, False),
                           "main_exit": partial(exercise, False, True)}))
