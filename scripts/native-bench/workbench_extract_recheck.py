"""I07/E01 and D02. Ordinary generated ZIPs on a private native workbench.

A failed refresh and a failed nested decode must each keep the prior data
and make the next action unambiguous. No file is removed to provoke failure.
"""
from hashlib import sha256
from io import BytesIO
import zipfile

import win32con as wc

from browser import only
from creation_controls import seed
from workbench import Access, ROOT, archive, launch, main, require, same_archive, same_tree, until
from workbench_batch import batch
from workbench_deep_identity import fresh as deep_fixture, private
from workbench_maintenance_more import fresh
from workbench_many_results import put, stamps


STALE = "归档已变更，刷新后再操作"
LIMIT = "已达到累计解码文件数量限制"


def replace_owned(path, original, updated):
    # Only overwrite a file created by this case, in place and without a gap.
    require(path.resolve(strict=True) == path and path.read_bytes() == original,
            "The disposable input changed unexpectedly")
    with path.open("r+b") as f:
        f.write(updated)
        f.truncate()
    require(path.read_bytes() == updated, "Input was not updated in place")


def folder_review(w, target):
    w.button("reports/", Access.ENTRY)
    w.key(wc.VK_RETURN)
    only(w, "reports/current.txt", "reports/other.txt")
    w.button("reports/current.txt", Access.ENTRY)
    w.button("解压选中", Access.BUTTON)
    w.wait_for("预计位置  " + str(target / "reports/current.txt"))
    w.button("解压范围 已选 1 项")
    w.wait_for("整个压缩包", Access.MENU)
    options = [i.name for i in w.ax.snapshot() if i.role == Access.MENU
               and i.name.startswith("当前目录") and "reports" in i.name]
    require(len(options) == 1, "Missing current-folder option")
    w.button("整个压缩包", Access.MENU)
    w.wait_for("预计位置  " + str(target))
    w.button("解压范围 整个压缩包")
    w.button(options[0], Access.MENU)
    w.wait_for("预计位置  " + str(target / "reports"))
    w.shot("04-reviewed-folder")
    w.button("解压", Access.BUTTON)


def refresh(exe, root, out, result):
    profile = fresh(root)
    require(exe.is_relative_to(ROOT) and exe.name == "qing-zip.exe"
            and b"QING_ZIP_ISOLATED" in exe.read_bytes(), "Use the local isolated workbench")
    seed(profile, sameFolder=True, deepExtract=False, reduceMotion=True, openAfter=False,
         closeAfter=False, remember=False)
    folder = root / "inputs"
    folder.mkdir()
    sample, target = folder / "daily.zip", folder / "daily"
    old = archive({"old.txt": b"old report"})
    invalid = b"An ordinary note with no archive directory.\n"
    selected = {"reports/current.txt": b"new report", "reports/other.txt": b"folder sibling"}
    members = {**selected, "outside.txt": b"out of scope"}
    new = archive(members)
    put(sample, old)
    with launch(exe, [sample], profile, out, result) as w:
        private(w, exe, profile)
        only(w, "old.txt")
        w.button("old.txt", Access.ENTRY)
        w.wait_for("解压选中", Access.BUTTON)
        w.wait_for("智能解压选中项", Access.BUTTON)
        replace_owned(sample, old, invalid)
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("刷新", Access.MENU)
        w.wait_for("关闭对话框", Access.BUTTON)
        until(lambda: any(i.name.startswith("状态  失败") for i in w.ax.snapshot()),
              "Invalid ZIP did not report failed refresh")
        w.absent("恢复 RAR…")
        w.absent("补齐分卷…")
        w.shot("01-failed")
        w.key(wc.VK_ESCAPE)
        w.wait_for(STALE)
        w.wait_for("刷新", Access.BUTTON)
        w.absent("智能解压选中项")
        w.absent("智能解压")
        # A request to review is safe, but the expired selection must not
        # create a sheet or dispatch a worker.
        w.button("解压选中", Access.BUTTON)
        w.wait_for(STALE)
        w.absent("保存到")
        w.absent("关闭对话框")
        w.shot("02-stale")
        require(set(folder.iterdir()) == {sample}, "Output appeared from the expired selection")
        replace_owned(sample, invalid, new)
        frozen = stamps([sample])
        w.button("刷新", Access.BUTTON)
        only(w, "reports/", "outside.txt")
        w.absent(STALE)
        w.absent("old.txt")
        w.wait_for("智能解压", Access.BUTTON)
        w.shot("03-new")
        folder_review(w, target)
        until(lambda: same_tree(target, selected), "Current folder or sibling missing")
        w.wait_for("智能解压  ·  daily.zip  ·  已完成", Access.BUTTON)
        w.shot("05-complete")
    require(set(root.iterdir()) == {profile, folder}
            and set(folder.iterdir()) == {sample, target}
            and set(target.iterdir()) == {target / "reports"}
            and set((target / "reports").iterdir()) == {target / name for name in selected}
            and stamps([sample]) == frozen, "Unexpected file or source mutation")
    same_tree(target, selected)
    same_archive(sample, members)
    result.update(old_sha256=sha256(old).hexdigest(), invalid_sha256=sha256(invalid).hexdigest(),
                  new_source=frozen, stale_disabled=True, reviewed=["selection", "all", "folder"],
                  published=sorted(selected))


def bad_crc():
    payload = b"ordinary inner content"
    stream = BytesIO()
    with zipfile.ZipFile(stream, "w", zipfile.ZIP_STORED) as z:
        z.writestr("note.txt", payload)
    data = stream.getvalue()
    require(data.count(payload) == 1, "Unexpected sample structure")
    altered = data.replace(payload, payload.upper())
    with zipfile.ZipFile(BytesIO(altered)) as z:
        require(z.namelist() == ["note.txt"] and z.testzip() == "note.txt",
                "Expected a readable directory and one failed CRC")
    return altered


def count_retry(exe, root, out, result):
    profile, recovery = deep_fixture(exe, root, 4)
    folder = root / "inputs"
    folder.mkdir()
    sample, target = folder / "primary.zip", folder / "primary"
    members = {"trouble.zip": bad_crc(), "verified.txt": b"keep this file"}
    original = archive(members)
    put(sample, original)
    before = stamps([sample])
    with launch(exe, [], profile, out, result) as w:
        private(w, exe, profile)
        with batch(w) as b:
            private(b, exe, profile)
            b.button("深度解压", Access.TAB)
            b.add(sample)
            b.button("资源上限", Access.BUTTON)
            b.field("累计文件数", 3, 8)  # Outer ZIP has two members. Inner ZIP has one.
            b.shot("01-budget")
            b.button("完成", Access.BUTTON)
            b.button("开始解压", Access.BUTTON)
            b.wait_for("跳过此项", Access.BUTTON)
            parent = f"{sample} → trouble.zip"
            prefix = f"待处理  {parent}\n"

            def reason():
                pending = [s[len(prefix):] for s in b.rows() if s.startswith(prefix)]
                return pending[0] if len(pending) == 1 else ""

            until(reason, "The failed child was not identified by its parent")
            first = reason()
            require(first and LIMIT not in first and "密码" not in first,
                    "Expected a plain decode failure before the budget ran out")
            stages = list(recovery.glob("deep-*"))
            require(len(stages) == 1, "Expected one recovery directory")
            stage = stages[0]

            def paused():
                require(set(folder.iterdir()) == {sample} and stamps([sample]) == before,
                        "Unexpected publication during pause")
                require(list(recovery.glob("deep-*")) == [stage], "Switched recovery directories")
                for name, data in members.items():
                    require([p.read_bytes() for p in stage.rglob(name)] == [data],
                            "Verified outer contents were not preserved")
                until(lambda: any("恢复目录  " + str(stage) in i.name for i in b.ax.snapshot()),
                      "Recovery folder was not identified in the receipt")

            paused()
            b.shot("02-decode-failed")
            b.button("继续", Access.BUTTON)
            until(lambda: LIMIT in reason(), "A failed decode was not counted toward the limit")
            second = reason()
            paused()
            b.shot("03-counted")
            b.button("跳过此项", Access.BUTTON)
            b.wait_for("新批次", Access.BUTTON)
            until(lambda: any(i.name.startswith("部分完成    2 个压缩包  ·  已保存 2 个文件  ·  2 层")
                              for i in b.ax.snapshot()), "Skipped child did not produce a partial receipt")
            require([row.splitlines()[0] for row in b.rows()] ==
                    [f"输出目录  {target}", f"保留压缩包  {parent}"],
                    "Wrong final output or retained child")
            b.shot("04-saved")
    require(set(root.iterdir()) == {profile, recovery, folder}
            and set(folder.iterdir()) == {sample, target}
            and set(target.iterdir()) == {target / name for name in members}
            and stamps([sample]) == before and sample.read_bytes() == original,
            "Unexpected output, source mutation or partial inner file")
    same_tree(target, members)
    same_archive(sample, members)
    result.update(source=before, first_reason=first, retry_reason=second, file_limit=3,
                  recovery_retained_during_pause=True, retained_child_sha256=sha256(members["trouble.zip"]).hexdigest())


if __name__ == "__main__":
    raise SystemExit(main({"refresh": refresh, "count_retry": count_retry}))
