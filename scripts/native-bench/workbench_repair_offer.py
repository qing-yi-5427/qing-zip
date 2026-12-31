"""I07. A synthetic ZIP held by a reader is not a damaged archive.

Use the existing private desktop harness and G: worktree TEMP. Only a
fresh fixture receives a short-lived ordinary read handle. A separate
CRC failure must still offer repair. Never activate repair or the shell.
"""
import win32con as wc

from browser import only, zip_file
from workbench import Access, ROOT, hosted_scratch, launch, main, require, until
from workbench_interrupted_edit import held_read, identity, phase
from workbench_recovery import damage


def isolated(root):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve() == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Use a fresh private G: worktree evidence TEMP")


def preserved(root, source, before):
    require(identity(source) == before and set(root.iterdir()) == {source, root / "profile"},
            "Reading or dismissing an offer modified an input or wrote a result")


def occupied(exe, root, out, result):
    isolated(root)
    source = zip_file(root, "source.zip", {"proof.txt": b"valid archive"})
    original = result["original"] = identity(source)
    with launch(exe, [source], root / "profile", out, result) as w:
        only(w, "proof.txt")
        # Same controlled exclusive read as interrupted_edit/held. The
        # source remains a normal existing ZIP, including during refresh.
        with held_read(root, source, original):
            w.button("压缩包更多操作", Access.BUTTON)
            w.button("刷新", Access.MENU)
            w.wait_for("重试", Access.BUTTON)
            phase(w, "失败")
            w.shot("01-busy")
            names = [i.name for i in w.ax.snapshot()]
            result["actions_offered"] = [name for name in names if name in (
                "重试", "修复 ZIP…", "恢复 RAR…", "补齐分卷…", "输入密码")]
            require(result["actions_offered"] == ["重试"],
                    "The application misclassified a held ordinary ZIP as damaged, split or locked")
            require(any("占用" in n or "其他程序" in n or "另一程序" in n or "另一个程序" in n
                        for n in names), "No actionable busy-file explanation")
        preserved(root, source, original)
        w.button("重试", Access.BUTTON)
        w.absent("重试")
        w.wait_for("proof.txt", Access.ENTRY)
        w.absent("刷新")
        only(w, "proof.txt")
        w.button("检查", Access.BUTTON)
        w.button("任务", Access.BUTTON)
        until(lambda: any("检查完整性" in i.name and "已完成" in i.name for i in w.ax.snapshot()),
              "The unlocked source did not pass integrity verification")
        w.shot("02-verified")
        w.key(wc.VK_ESCAPE)
    preserved(root, source, original)
    result.update(released=True, verified_after_retry=True, source_preserved=True)


def crc(exe, root, out, result):
    isolated(root)
    source = root / "source.zip"
    # Existing fixture helper verifies the archive and identifies the
    # single corrupt member with Python's independent CRC check.
    damage(source)
    original = result["original"] = identity(source)
    with launch(exe, [source], root / "profile", out, result) as w:
        only(w, "other.txt", "safe.txt")
        w.button("检查", Access.BUTTON)
        phase(w, "失败")
        w.wait_for("修复 ZIP…", Access.BUTTON)
        names = [i.name for i in w.ax.snapshot()]
        require(names.count("修复 ZIP…") == 1 and not any(n in names for n in (
            "恢复 RAR…", "补齐分卷…", "输入密码", "完整性检查通过。")),
            "A CRC failure was misclassified or the repair offer was lost")
        w.shot("01-crc-offer")
        w.key(wc.VK_ESCAPE)
        only(w, "other.txt", "safe.txt")
    preserved(root, source, original)
    result.update(corrupt_member="other.txt", repair_offered=True, source_preserved=True)


if __name__ == "__main__":
    raise SystemExit(main({"occupied": occupied, "crc": crc}))
