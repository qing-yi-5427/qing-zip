"""A short set of ordinary, generated REV fixtures must never expose a copy.

Only local rars 0.11 test data is used. The selected REV always exists.
The second launch supplies one more verified volume in the test directory.
"""
from workbench import Access, ROOT, launch, main, require, until
from workbench_rar import family, files, fixtures
from workbench_sync_review import identity


def review(w, rev, target):
    w.button("工具箱", Access.BUTTON)
    w.button("恢复 RAR", Access.BUTTON)
    w.button("全新目录", Access.EDIT)
    w.input.text(str(target))
    w.button("RAR 或 REV", Access.EDIT)
    w.input.text(str(rev))
    w.wait_for("开始恢复", Access.BUTTON)


def insufficient(exe, root, out, result):
    require(root.is_relative_to(ROOT / "evidence") and not any(root.iterdir())
            and exe.is_relative_to(ROOT) and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Use the local isolated test workbench")
    profile, source, target = root / "profile", root / "src", root / "restored"
    missing = [f"multivol_rev.part{n}.rar" for n in (2, 3, 4)]
    complete = family(source, missing)
    rev = source / "multivol_rev.part1.rev"
    before = {p.name: identity(p) for p in source.iterdir()}
    require(sorted(before) == sorted(["multivol_rev.part1.rar", "multivol_rev.part5.rar",
                                      rev.name, "multivol_rev.part2.rev"]), "Fixture changed")
    with launch(exe, [], profile, out, result) as w:
        review(w, rev, target)
        w.shot("01-selected", .45)
        w.button("开始恢复", Access.BUTTON)
        reason = "恢复卷不足，还需 1 个有效的 REV 文件"
        until(lambda: any(reason in i.name for i in w.ax.snapshot()), "Missing precise REV error")
        w.absent("打开恢复副本")
        w.absent("恢复后的完整压缩包已通过校验。")
        w.shot("02-insufficient")
    require(set(root.iterdir()) == {profile, source}
            and {p.name: identity(p) for p in source.iterdir()} == before,
            "Failed recovery wrote an output or changed an input")
    result.update(originals=before, reason=reason, no_incomplete_output=True)
    item = source / missing[-1]
    with item.open("xb") as stream:
        stream.write((fixtures() / item.name).read_bytes())
    supplied = identity(item)
    require(supplied["sha256"] == complete[item.name], "Unexpected additional test volume")
    with launch(exe, [], profile, out, result) as w:
        review(w, rev, target)
        w.shot("03-supplied", .45)
        w.button("开始恢复", Access.BUTTON)
        w.wait_for("已使用 REV 恢复卷重建 2 个分卷。")
        w.wait_for("恢复后的完整压缩包已通过校验。")
        w.wait_for("打开恢复副本", Access.BUTTON)
        w.shot("04-verified")
        w.button("打开恢复副本", Access.BUTTON)
        w.wait_for("random_16k.bin", Access.ENTRY)
        w.shot("05-opened")
    require(files(target) == complete and len(list(target.iterdir())) == len(complete)
            and {p.name: identity(p) for p in source.iterdir()} == before | {item.name: supplied}
            and set(root.iterdir()) == {profile, source, target},
            "Unexpected recovery files, contents or source mutation")
    result.update(supplied=item.name, restored=complete, rebuilt=missing[:2], sources_unchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({"insufficient": insufficient}))
