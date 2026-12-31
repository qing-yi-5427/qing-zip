"""M02. Revisiting a non-empty sync plan after changing write protection.

Review only. No submission, deletion, system clipboard or external programs.
The ephemeral credential belongs only to the new draft and is never logged.
"""
import secrets

import win32con as wc

from workbench import Access, main, require
from workbench_sync_review import (APPROVE, CHECK, CHECKBOX, REVIEW, back, checked, fixtures,
                                   identity, intact, removed, review, start)
from workbench_vault import checked as check_profile, launch, protected, type_known


def protection(exe, root, out, result):
    sources = fixtures(root)
    sample, profile = root / "sync.zip", root / "profile"
    original = identity(sample)
    result.update(original=original, reviews=[])
    known = secrets.token_hex(16)
    try:
        with launch(exe, [sample], profile, out, result) as w:
            w.wait_for("marker-A.txt", Access.ENTRY)
            start(w, root)
            review(w, result, "docs", "A")
            back(w)
            intact(root, original, sources, "A")
            w.button("为新写入的文件设置密码")
            type_known(w, "密码", known)
            type_known(w, "确认密码", known)
            w.button(CHECK, Access.BUTTON)
            w.wait_for(REVIEW)
            w.wait_for("将删除包内 1 项。提交时会再次核对来源与原包。")
            w.wait_for(APPROVE, CHECKBOX)
            w.wait_for(removed("docs", "A").split("/")[-1], Access.ENTRY)
            require(checked(w) == 0, "The previous deletion approval was retained")
            # Never commit or capture the populated draft, including on failure.
            back(w)
            w.key(wc.VK_ESCAPE)
            w.wait_for("marker-A.txt", Access.ENTRY)
            w.absent(CHECK)
            w.shot("02-returned")
        check_profile(profile, known, False)
    finally:
        intact(root, original, sources, "A")
    result.update(new_approval=False, cancelled=True, unmodified=True)


if __name__ == "__main__":
    raise SystemExit(main({"protection": protected(protection)}))
