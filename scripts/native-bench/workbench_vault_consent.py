"""P04. Unused input and conflicts must not create a saved entry.

Each isolated case invents one ephemeral value. No other credential, shell,
clipboard or automatic retry. Only capture a blank form or a finished task.
"""
import secrets

from creation_controls import seed
from workbench import Access, ROOT, TEXT, archive, main, require, same_archive, until
from workbench_deep_session import reach
from workbench_extract_checks import stamp
from workbench_scope import DEEP, ROOT as MANUAL, roomy
from workbench_vault import EMPTY, SAVE, book, checked, create, launch, protected, type_known


def fresh(exe, root):
    require(root.is_relative_to(ROOT / "evidence") and not any(root.iterdir()),
            "Use a fresh worktree test profile")
    require(exe.is_relative_to(ROOT) and exe.name == "qing-zip.exe", "Use the local workbench")
    profile = root / "profile"
    seed(profile, sameFolder=True, overwrite="error", remember=False,
         closeAfter=False, openAfter=False, deepExtract=False, reduceMotion=True)
    return profile


def still_empty(exe, profile, out, result, known):
    checked(profile, known, False)
    with launch(exe, [], profile, out, result) as w:
        book(w)
        w.wait_for(EMPTY)
        w.shot("03-empty-after-restart")
    checked(profile, known, False)
    result.update(empty_after_restart=True, no_database=True, cleartext_absent=True)


def unused(exe, root, out, result):
    profile = fresh(exe, root)
    known = secrets.token_hex(14)
    folder = root / "fixtures"
    folder.mkdir()
    source = folder / "plain.zip"
    members = {"public.txt": TEXT, "letter.txt": b"another file"}
    source.write_bytes(archive(members))
    initial = stamp(source)
    with launch(exe, [source], profile, out, result) as w:
        roomy(w)
        w.wait_for("public.txt", Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        w.button(DEEP)
        w.button(MANUAL)
        w.wait_for("密码", Access.EDIT)
        reach(w, "成功解压后记住用过的密码")
        w.shot("01-allow-if-used")
        type_known(w, "密码", known)
        w.button("解压", Access.BUTTON)
        label = "深度解压  ·  plain.zip  ·  已完成"
        w.wait_for(label, Access.BUTTON)
        w.absent("密码")
        w.shot("02-completed")
    still_empty(exe, profile, out, result, known)
    target = folder / "plain"
    require(set(folder.iterdir()) == {source, target} and stamp(source) == initial,
            "Unexpected source or destination after completion")
    same_archive(source, members)
    require({x.name: x.read_bytes() for x in target.iterdir()} == members, "Wrong output")
    result.update(unencrypted_root=True, opted_in=True, verified_files=len(members))


def conflict(exe, root, out, result):
    profile = fresh(exe, root)
    known = secrets.token_hex(14)
    sample, output = create(exe, root, out, result, known, False)
    checked(profile, known, False)
    initial = stamp(sample)
    with launch(exe, ["--extract-here", sample], profile, out, result) as w:
        w.wait_for("需要密码")
        w.button(SAVE)
        w.shot("01-allow-if-used")
        type_known(w, "密码", known)
        output.parent.mkdir()
        with output.open("xb") as f:
            f.write(b"a newly claimed name")
        reserved = stamp(output)
        w.button("继续", Access.BUTTON)
        until(lambda: any("同名" in item.name and ("已有" in item.name or "已存在" in item.name)
                          for item in w.ax.snapshot()), "Expected a destination conflict")
        w.absent("需要密码")
        w.absent("密码")
        w.absent("查看结果")
        w.shot("02-conflict")
    still_empty(exe, profile, out, result, known)
    require(stamp(sample) == initial and stamp(output) == reserved
            and set(sample.parent.rglob("*")) == {sample, output.parent, output}
            and (root / "project" / "file.txt").read_bytes() == TEXT, "Unexpected write")
    result.update(conflict=True, opted_in=True, source_unchanged=True, claimed_name_preserved=True)


if __name__ == "__main__":
    raise SystemExit(main({f.__name__: protected(f) for f in (unused, conflict)}))
