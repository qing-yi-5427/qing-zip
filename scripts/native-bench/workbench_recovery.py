"""Native ZIP repair and recovery of one selected, independently verified member."""
import time
import zipfile

import win32con as wc

from host import digest
from workbench import Access, TEXT, launch, main, require, same_archive, same_tree, until


def damage(sample):
    with zipfile.ZipFile(sample, "x", compression=zipfile.ZIP_STORED) as z:
        z.writestr("safe.txt", TEXT)
        z.writestr("other.txt", b"damaged record")
    original = sample.read_bytes()
    altered = original.replace(b"damaged record", b"DAMAGED record")
    require(original != altered and len(altered) == len(original), "Expected payload mutation")
    sample.write_bytes(altered)
    with zipfile.ZipFile(sample) as z:
        require(z.testzip() == "other.txt", "Wrong member failed CRC")
    return digest(sample)


def adjusted(w, field, suffix):
    w.button(field, Access.EDIT)
    w.key(wc.VK_END)
    w.input.text(suffix)
    time.sleep(.13)


def zip_repair(exe, root, out, result):
    path = root/"notes.zip"
    before = damage(path)
    repaired = root/"notes - 已修复.zip"
    with launch(exe, [path], root/"profile", out, result) as w:
        w.wait_for("safe.txt", Access.ENTRY)
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("修复 ZIP…", Access.MENU)
        w.wait_for("开始恢复")
        w.shot("01-path")
        w.button("开始恢复")
        w.wait_for("已恢复 1 项  ·  跳过 1 条记录")
        require(any(x.name.startswith("状态  部分完成") for x in w.ax.snapshot()),
                "A ZIP with a rejected entry must be marked partial")
        w.wait_for("原包  已保留")
        w.wait_for("跳过    大小或 CRC 不符", Access.ENTRY)
        w.shot("02-partial")
        same_archive(repaired, {"safe.txt":TEXT})
        w.button("打开修复包")
        w.wait_for(repaired.name, Access.TAB)
        w.wait_for("safe.txt", Access.ENTRY)
        w.absent("other.txt")
        w.shot("03-new-tab")
    require(before == digest(path), "Repair changed source ZIP")
    result.update(source_hash=before, recovered_sha256=digest(repaired), verified_members=1,
                  discarded_records=1, source_preserved=True, output_opened=True)


def zip_retry(exe, root, out, result):
    path = root/"project.zipx"
    before = damage(path)
    taken = root/"project - 已修复.zip"
    taken.write_bytes(b"existing output")
    old = digest(taken)
    revised = root/(taken.name+".copy.zip")
    with launch(exe, [], root/"profile", out, result) as w:
        w.button("工具箱")
        w.button("修复 ZIP")
        require(w.wait_for("损坏的压缩包", Access.EDIT).focus, "Source field not focused")
        w.input.text(str(path))
        time.sleep(.14)
        w.button("开始恢复")
        w.wait_for("调整恢复设置…")
        w.absent("打开修复包")
        w.shot("01-existing")
        require(digest(taken) == old and digest(path) == before, "Failed repair changed input")
        w.button("调整恢复设置…")
        w.wait_for("修复后保存为", Access.EDIT)
        adjusted(w,"修复后保存为",".copy.zip")
        w.button("开始恢复")
        w.wait_for("打开修复包")
        w.shot("02-retry")
        same_archive(revised, {"safe.txt":TEXT})
        w.button("重新检查")
        w.wait_for("完整性检查通过。")
        w.wait_for("来源任务  恢复 ZIP  ·  " + path.name)
        w.shot("03-check")
        w.button("查看原任务", Access.BUTTON)
        w.wait_for(f"最近单独复查  {revised.name}  ·  已完成")
        w.wait_for("已恢复 1 项  ·  跳过 1 条记录")
        verified = digest(revised)
        # A different archive is now at the same path. A failing independent
        # check must not alter the original receipt or re-publish anything.
        revised.write_bytes(path.read_bytes())
        w.button("重新检查")
        w.wait_for("来源任务  恢复 ZIP  ·  " + path.name)
        until(lambda: any(x.name.startswith("状态  失败") for x in w.ax.snapshot()),
              "Recheck did not detect the new CRC failure")
        w.absent("完整性检查通过。")
        w.shot("04-changed")
        w.button("查看原任务", Access.BUTTON)
        w.wait_for(f"最近单独复查  {revised.name}  ·  失败")
        w.wait_for("已恢复 1 项  ·  跳过 1 条记录")
        require(any(i.name.startswith("状态  部分完成") for i in w.ax.snapshot()),
                "Later check rewrote original recovery status")
        w.shot("05-original")
        w.key(wc.VK_ESCAPE)
    require(digest(taken) == old and digest(path) == before == digest(revised),
            "Retry or recheck changed existing files")
    result.update(source_hash=before, recovered_sha256=verified, prior_output_preserved=True,
                  original_receipt_preserved=True, subsequent_crc_error=True, source_preserved=True)


def selection(exe, root, out, result, *, select_bad=False):
    path = root/"notes.zip"
    before = damage(path)
    target = root/"destination"
    target.mkdir()
    existing = target/"notes-取回"
    existing.mkdir()
    sentinel = {"prior.txt": b"prior contents"}
    (existing/"prior.txt").write_bytes(sentinel["prior.txt"])
    recovered = target/"notes-取回 (1)"
    member = "other.txt" if select_bad else "safe.txt"
    with launch(exe, [path], root/"profile", out, result) as w:
        w.button(member, Access.ENTRY)
        w.button("解压选中")
        require(w.wait_for("保存到", Access.EDIT).focus, "Destination field not focused")
        w.input.text(str(target))
        w.button("解压", Access.BUTTON)
        w.wait_for("尝试救援已选 ZIP 条目…")
        w.shot("01-strict-refusal")
        same_tree(target, {"notes-取回/prior.txt":sentinel["prior.txt"]})
        w.button("尝试救援已选 ZIP 条目…")
        w.wait_for("仅取回已选项目")
        w.wait_for(member, Access.ENTRY)
        w.key(wc.VK_ESCAPE)
        w.wait_for("重试位置")
        w.button("尝试救援已选 ZIP 条目…")
        w.wait_for("取回范围  已选 1 项")
        w.shot("02-selection",.38)
        require(not recovered.exists(), "Preview wrote a destination")
        w.button("校验并取回")
        if select_bad:
            until(lambda: any(x.name.startswith("状态  失败") for x in w.ax.snapshot()),
                  "A member with failed CRC was accepted")
            w.absent("已校验并救援  1")
            require(not recovered.exists(), "Broken selection published")
        else:
            w.wait_for("已校验并救援  1")
            w.wait_for("仅对救援的条目完成校验，无法确认整个归档完整。")
            w.wait_for("原包  已保留")
            same_tree(recovered, {"safe.txt": TEXT})
        w.shot("03-selection-result")
    require(before == digest(path), "Selected recovery changed the input")
    contents = {"notes-取回/prior.txt": sentinel["prior.txt"]}
    if not select_bad:
        contents["notes-取回 (1)/safe.txt"] = TEXT
    same_tree(target, contents)
    result.update(source_hash=before, source_preserved=True, ordinary_extraction_blocked=True,
                  damaged_selection_refused=select_bad, selected=member,
                  recovered=0 if select_bad else 1, old_folder_preserved=True)


def reject_broken(exe, root, out, result):
    selection(exe, root, out, result, select_bad=True)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__:case for case in
                           (zip_repair, zip_retry, selection, reject_broken)}))
