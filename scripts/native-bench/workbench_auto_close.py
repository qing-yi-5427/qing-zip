"""Require agreement across overlapping extractions before closing a workbench."""
from creation_controls import seed, read_prefs
from workbench import Access, launch, main, require, until
from workbench_parallel import active, pack, submit, verify
from workbench_scope import roomy

CLOSE = "完成后关闭窗口"


def together(exe, root, out, result, *, agree, cancel=False):
    # Allow time to reach the live cancel button even on a paced desktop.
    # A finished job still fails this case, and the first must outlive it.
    first = pack(root, "earlier", 17400 if cancel else 8700)
    second = pack(root, "later", 7200 if cancel else 1900)
    profile = root/"profile"
    seed(profile, theme="light", sameFolder=True, closeAfter=agree, reduceMotion=True)
    with launch(exe, [first[0], second[0]], profile, out, result, accept_exit=True) as w:
        w.wait_for(second[0].name, Access.TAB)
        roomy(w)
        if agree:
            submit(w, first)
        else:
            active(w, first)
            w.button("解压到", Access.BUTTON)
            w.button("完成选项")
            w.button(CLOSE)
            w.shot("01-earlier-closes")
            w.button("解压", Access.BUTTON)
            w.absent("保存到")
        submit(w, second)
        w.wait_for("2 项任务运行中", Access.BUTTON)
        w.button("任务", Access.BUTTON)
        if cancel:
            w.wait_for("取消  ·  智能解压  ·  later.zip", Access.BUTTON)
        w.shot("02-overlap", 0)
        if cancel:
            w.button("取消  ·  智能解压  ·  later.zip", Access.BUTTON)
        staying = not agree or cancel
        if staying:
            def status(name, state):
                prefix = "智能解压  ·  " + name + ".zip  ·  "
                return any(i.name.startswith(prefix) and state in i.name for i in w.ax.snapshot())
            until(lambda: not w.app.alive() or
                  status("later", "已取消" if cancel else "已完成"),
                  "Later extraction did not finish", 60)
            require(w.app.alive() and status("earlier", "已用"),
                    "Did not observe reversed completion")
            w.shot("03-reversed", 0)
            until(lambda: not w.app.alive() or status("earlier", "已完成"),
                  "First extraction did not finish", 60)
            require(w.app.alive(), "An earlier auto-close overrode its peer")
            w.shot("04-remains")
        else:
            until(lambda: not w.app.alive(), "Both jobs requested close", 60)
    restored = read_prefs(profile)["closeAfter"]
    require(restored == agree, "Last successful preference not retained")
    result.update(closeAfter=restored, staying=staying, cancelled=cancel,
                  verified=verify(first)+verify(second, published=not cancel))


def disagree(*args):
    together(*args, agree=False)


def agree(*args):
    together(*args, agree=True)


def cancel(*args):
    together(*args, agree=True, cancel=True)


if __name__ == "__main__":
    raise SystemExit(main(dict(disagree=disagree, agree=agree, cancel=cancel)))
