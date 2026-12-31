"""E05. A retried selected member must retain explicit, non-default ZIP decoding.

Same isolated desktop and helpers as workbench_interrupted_edit.py. Append
only to a fresh fixture file between review and approval. The application
must never replace it. No password, shell, external editor or clipboard.
"""
import win32con as wc

from browser import entries, only
from creation_controls import seed
from workbench import Access, ROOT, hosted_scratch, launch, main, require, until
from workbench_encodings import sample
from workbench_encoding_extract import choose
from workbench_interrupted_edit import (
    CHANGED, RENAME, identity, open_completed, path_receipt, phase, refused,
)
from workbench_many_results import put, tall


def retry_decoding(exe, root, out, result):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve() == root and root.is_relative_to((ROOT / "evidence").resolve())
            and not any(root.iterdir()), "Use a fresh G: worktree evidence TEMP or hosted scratch fixture")
    path, profile = root / "source.zip", root / "profile"
    seed(profile, overwrite="rename", sameFolder=False, deepExtract=False,
         openAfter=False, closeAfter=False, reduceMotion=True)
    big5, markers, digest = sample(path, "cp950", "測試", 3)
    raw = [name.encode("cp950") for name in big5]
    gbk = [data.decode("gbk") for data in raw]
    require([name.encode("gbk") for name in gbk] == raw and big5[1] != gbk[1],
            "Expected distinct lossless interpretations")
    original = result["source"] = identity(path)
    require(original["sha256"] == digest, "ZIP changed during setup")
    with launch(exe, [path], profile, out, result) as w:
        until(lambda: len(entries(w)) == 3, "Missing automatic listing")
        tall(w, 1100)
        automatic = [name for name, _ in entries(w)]
        require(len(automatic) == 3 and len(set(automatic)) == 3, "Unstable auto listing")
        # The local auto-detection rule may change. Always exercise a real
        # difference; an accidental fallback must not pass this test.
        label, names = (("简体中文 GBK", gbk) if big5[1] in automatic
                        else ("繁体中文 Big5", big5))
        member = names[1]
        require(member not in automatic and member.startswith("02-")
                and member.endswith(".txt") and all(c.isalnum() or c in "-." for c in member),
                "Expected a unique ordinary filename differing from auto")
        choose(w, label, names)
        old = root / member
        numbered = root / (old.stem + " (1).txt")
        before, addition = b"prior local text", b" with a more recent local change"
        put(old, before)
        previous = identity(old)
        original_set = {profile, path, old}
        result.update(automatic=automatic, decoding=label, selected=member, preexisting=previous)
        w.button(member, Access.ENTRY)
        w.button("解压选中", Access.BUTTON)
        w.wait_for("解压范围 已选 1 项")
        w.wait_for("同名文件 " + RENAME)
        w.wait_for("预计位置  " + str(old))
        # The rename policy is automatic unless the user requested a review.
        w.button("查看同名文件", Access.BUTTON)
        w.wait_for("目标位置  " + str(old))
        w.shot("01-preview")
        w.key(wc.VK_ESCAPE)
        w.wait_for("解压范围 已选 1 项")
        w.button("解压", Access.BUTTON)
        w.wait_for("目标位置  " + str(old))
        w.wait_for(RENAME, Access.BUTTON)
        w.shot("02-reviewed")
        require(old.parent == root and old.resolve(strict=True) == old
                and identity(old) == previous and set(root.iterdir()) == original_set,
                "Unexpected local target before the review interruption")
        # r+b never creates a missing file. The extra bytes are written only
        # after confirming the contents of the just-created fixture.
        with old.open("r+b") as stream:
            require(stream.read() == before, "Unexpected local text")
            stream.seek(0, 2)
            stream.write(addition)
        current = result["changed"] = identity(old)
        require(old.read_bytes() == before + addition
                and current["file_id"] == previous["file_id"], "Bad fixture edit")
        w.button(RENAME, Access.BUTTON)
        refused(w, CHANGED)
        w.wait_for("同名文件 " + RENAME)
        require(set(root.iterdir()) == original_set and identity(old) == current
                and identity(path) == original, "An obsolete review wrote files")
        w.shot("03-stale")
        w.button("重试", Access.BUTTON)
        w.wait_for("目标位置  " + str(old))
        w.wait_for(RENAME, Access.BUTTON)
        until(lambda: any(i.name.startswith(f"已有版本  {current['size']} B    ·    ")
                          for i in w.ax.snapshot()), "New review did not show the modified size")
        require(set(root.iterdir()) == original_set and identity(old) == current,
                "Retry published before fresh approval")
        w.shot("04-reviewed-again")
        w.button(RENAME, Access.BUTTON)
        expected = markers[1].encode("ascii")
        until(lambda: numbered.read_bytes() == expected,
              "Explicit encoding, selected bytes or rename lost on retry")
        only(w, *names)
        open_completed(w, path)
        phase(w, "已完成")
        for text in ("文件  1", "自动改名  1", "跳过  0", "原包  已保留"):
            w.wait_for(text)
        result["renamed_receipt"] = path_receipt(
            w, "保留两份    " + numbered.name, numbered, "原目标    " + str(old))
        w.shot("05-renamed")
    require(set(root.iterdir()) == original_set | {numbered}
            and identity(path) == original and identity(old) == current
            and numbered.read_bytes() == expected, "Unexpected files, content or source update")
    result.update(nondefault_decoding=True, changed_target_refused=True,
                  rechecked=True, unselected_omitted=True, numbered=identity(numbered))


if __name__ == "__main__":
    raise SystemExit(main({"retry_decoding": retry_decoding}))
