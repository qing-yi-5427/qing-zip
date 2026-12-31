"""Interrupt reviewed extractions on disposable, ordinary ZIPs and text files.

Only the supplied private desktop and its Job receive input. No real editor,
shell command, overwrite approval, clipboard or recycling action is involved.
"""
from contextlib import contextmanager
from functools import partial
from io import BytesIO
import os
import zipfile

import win32con as wc
import win32file

from creation_controls import seed
from host import digest
from workbench import Access, ROOT, launch, main, require, until
from workbench_many_results import detail, put, tall


MEMBER = "report.txt"
OTHER = "already.txt"
NUMBERED = "report (1).txt"
ORIGINAL = b"existing data"
NEW = b"reviewed payload v1"
OTHER_BYTES = b"another file"
SKIPPED = "仅重试已跳过的项目"
RENAME = "为新文件改名"
STALE = "压缩包已变化或无法确认版本。请刷新后重新选择。"
CHANGED = "同名文件清单已变化，请重新查看并确认解压。"


def sample(payload):
    # Keep names, size and all ZIP timestamps identical across the switch.
    stream = BytesIO()
    with zipfile.ZipFile(stream, "w", zipfile.ZIP_STORED) as z:
        for name, body in ((MEMBER, payload), (OTHER, OTHER_BYTES)):
            z.writestr(zipfile.ZipInfo(name, (2025, 9, 2, 12, 20, 0)), body)
    return stream.getvalue()


def identity(file):
    info = file.stat()
    return dict(volume=info.st_dev, file_id=info.st_ino, modified=info.st_mtime_ns,
                size=info.st_size, sha256=digest(file))


def fixture(root, policy):
    evidence = ROOT / "evidence"
    if os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted":
        allowed = (os.environ.get("RUNNER_ARCH") == "X64"
                   and os.environ.get("QING_ZIP_ISOLATED") == "1"
                   and root.parent == evidence / "scratch")
    else:
        allowed = root.drive.upper() == "G:" and root.is_relative_to(evidence.resolve())
    require(allowed and root.name.startswith("qing-native-") and root.resolve(strict=True) == root
            and not any(root.iterdir()), "Use a new private worktree evidence directory")
    path, existing, profile = root/"source.zip", root/MEMBER, root/"profile"
    seed(profile, overwrite=policy, sameFolder=False, deepExtract=False, reduceMotion=True,
         openAfter=False, closeAfter=False)
    put(path, sample(NEW))
    put(existing, ORIGINAL)
    return path, existing, profile


def replace_own_file(root, target, before, data):
    require(target.parent == root and target.name in ("source.zip", MEMBER)
            and target.resolve(strict=True) == target and identity(target) == before,
            "Unexpected replacement target")
    other = root/("revision" + target.suffix)
    put(other, data)
    os.utime(other, ns=(before["modified"], before["modified"]))
    candidate = identity(other)
    require(candidate["file_id"] != before["file_id"] and candidate["sha256"] != before["sha256"],
            "Replacement is not distinct")
    other.replace(target)
    require(identity(target) == candidate, "Replacement identity mismatch")
    return candidate


@contextmanager
def held_read(root, path, expected):
    require(path == root/"source.zip" and path.resolve(strict=True) == path
            and identity(path) == expected, "Only the generated ZIP may be held")
    # Open the existing ordinary file for reading, temporarily denying sharing.
    handle = win32file.CreateFile(str(path), wc.GENERIC_READ, 0, None, wc.OPEN_EXISTING,
                                  wc.FILE_ATTRIBUTE_NORMAL, None)
    try:
        yield
    finally:
        handle.Close()


def phase(w, status):
    prefix = "状态  " + status + "  ·  "
    until(lambda: sum(i.name.startswith(prefix) for i in w.ax.snapshot()) == 1,
          "No unique task status " + status)


def refused(w, reason):
    w.wait_for(reason)
    w.wait_for("重试位置", Access.EDIT)
    w.wait_for("重试", Access.BUTTON)
    phase(w, "失败")
    w.absent("确认替换")


def path_receipt(w, label, path, origin):
    w.wait_for(label, Access.ENTRY)
    w.key(wc.VK_HOME)
    selected = detail(w, label, path)
    require(selected == f"{label}\n{path}\n{origin}", f"Incomplete path receipt: {selected!r}")
    return selected


def renamed(w, root, result):
    w.wait_for("自动改名  1")
    phase(w, "已完成")
    w.wait_for("文件  1")
    w.wait_for("跳过  0")
    w.wait_for("原包  已保留")
    result["renamed_receipt"] = path_receipt(
        w, "保留两份    " + NUMBERED, root/NUMBERED, "原目标    " + str(root/MEMBER))
    require((root/NUMBERED).read_bytes() == NEW, "Wrong renamed content")


def retry_skipped(exe, root, out, result, *, locked):
    path, old, profile = fixture(root, "skip")
    source = result["original"] = identity(path)
    prior = result["preexisting"] = identity(old)
    published = root/OTHER
    numbered = root/NUMBERED
    with launch(exe, ["--extract-here", path], profile, out, result) as w:
        w.wait_for(SKIPPED, Access.BUTTON)
        tall(w)
        phase(w, "部分完成")
        w.wait_for("跳过  1")
        w.wait_for("原包  已保留")
        result["skip_receipt"] = path_receipt(w, "跳过条目    " + MEMBER, old, "包内    " + MEMBER)
        first = result["published"] = identity(published)
        require(published.read_bytes() == OTHER_BYTES and identity(old) == prior
                and set(root.iterdir()) == {profile, path, old, published},
                "Initial skip changed the conflict or published extra files")
        w.shot("01-skip")
        w.button(SKIPPED, Access.BUTTON)
        w.wait_for("仅重试 1 项，仍有同名文件时为新文件改名。原包保留。")
        w.wait_for("开始重试", Access.BUTTON)
        w.shot("02-plan")
        if locked:
            with held_read(root, path, source):
                w.button("开始重试", Access.BUTTON)
                refused(w, STALE)
            result["ordinary_handle_released"] = True
        else:
            source = result["replacement"] = replace_own_file(
                root, path, source, sample(b"reviewed payload v2"))
            require(source["size"] == result["original"]["size"] and
                    source["modified"] == result["original"]["modified"],
                    "Expected a same-size, same-time replacement")
            w.button("开始重试", Access.BUTTON)
            refused(w, STALE)
        tall(w)
        w.wait_for("同名文件 " + RENAME)
        w.shot("03-refused")
        require(set(root.iterdir()) == {profile, path, old, published} and identity(path) == source
                and identity(old) == prior and identity(published) == first,
                "Unconfirmed input changed the source or published files")
        if locked:
            w.button("重试", Access.BUTTON)
            until(lambda: numbered.read_bytes() == NEW, "Retry after release did not publish")
            w.wait_for("查看结果", Access.BUTTON)
            w.button("详情", Access.BUTTON)
            renamed(w, root, result)
            w.shot("04-retried")
            result["numbered"] = identity(numbered)
    files = {profile, path, old, published}
    if locked:
        files.add(numbered)
    require(set(root.iterdir()) == files and identity(path) == source and identity(old) == prior
            and identity(published) == first, "A prior output, source or unrelated item was modified")
    result.update(refused_stale=True, already_written_untouched=True, retried_after_unlock=locked)


def open_completed(w, sample_path):
    # Two attempts have the same archive label. Act only on the details button
    # inside the successful row, after both statuses have been published.
    w.button("任务", Access.BUTTON)
    label = "解压  ·  " + sample_path.name
    done, failed = label + "  ·  已完成  ·  ", label + "  ·  失败  ·  "
    def target():
        rows = w.ax.snapshot()
        complete = [i for i in rows if i.name.startswith(done)]
        if len(complete) != 1 or sum(i.name.startswith(failed) for i in rows) != 1:
            return None
        _, top, _, bottom = complete[0].rect
        matches = [i for i in rows if i.role == Access.BUTTON and i.name == "详情  ·  " + label
                   and top <= (i.rect[1] + i.rect[3])/2 < bottom]
        return matches[0].rect if len(matches) == 1 else None

    until(target, "No unique completed task among the two attempts")
    rect = target()
    require(rect and rect == target(), "Completed row moved")
    left, top, right, bottom = rect
    _, _, width, height = w.app.info(w.hwnd)["client"]
    require(0 <= left < right <= width and 0 <= top < bottom <= height, "Clipped details button")
    x, y = (left+right)/(2*w.input.scale), (top+bottom)/(2*w.input.scale)
    w.input.click(x, y)
    w.record["actions"].append(["Completed extraction details", x, y])


def destination_changed(exe, root, out, result):
    path, old, profile = fixture(root, "rename")
    source = result["original"] = identity(path)
    previous = result["preexisting"] = identity(old)
    numbered = root/NUMBERED
    updated = b"a later local revision of the original text"
    with launch(exe, [path], profile, out, result) as w:
        w.wait_for(MEMBER, Access.ENTRY)
        tall(w, 1100)
        w.button(MEMBER, Access.ENTRY)
        w.button("解压选中", Access.BUTTON)
        w.wait_for("解压范围 已选 1 项")
        w.wait_for("同名文件 " + RENAME)
        w.button("查看同名文件", Access.BUTTON)
        w.wait_for("目标位置  " + str(old))
        w.key(wc.VK_ESCAPE)
        w.wait_for("解压范围 已选 1 项")
        w.button("解压", Access.BUTTON)
        w.wait_for(RENAME, Access.BUTTON)
        w.wait_for("目标位置  " + str(old))
        w.shot("01-reviewed")
        current = result["replacement"] = replace_own_file(root, old, previous, updated)
        w.button(RENAME, Access.BUTTON)
        refused(w, CHANGED)
        w.wait_for("同名文件 " + RENAME)
        w.shot("02-refused")
        require(set(root.iterdir()) == {path, old, profile} and identity(old) == current,
                "Old approval wrote or replaced a file")
        w.button("重试", Access.BUTTON)
        w.wait_for("目标位置  " + str(old))
        w.wait_for(RENAME, Access.BUTTON)
        until(lambda: any(i.name.startswith(f"已有版本  {len(updated)} B    ·    ")
                          for i in w.ax.snapshot()), "Review did not show the replacement size")
        w.shot("03-rechecked")
        require(not numbered.exists() and identity(old) == current, "Published before new acceptance")
        w.button(RENAME, Access.BUTTON)
        until(lambda: numbered.read_bytes() == NEW, "Missing selected output after re-confirmation")
        open_completed(w, path)
        renamed(w, root, result)
        w.shot("04-retried")
    require(set(root.iterdir()) == {profile, path, old, numbered} and identity(path) == source
            and identity(old) == current and numbered.read_bytes() == NEW,
            "Selection expanded or an original changed")
    result.update(changed_target_refused=True, rechecked=True, unselected_omitted=True,
                  numbered=identity(numbered))


CASES = dict(replaced=partial(retry_skipped, locked=False), held=partial(retry_skipped, locked=True),
             destination=destination_changed)


if __name__ == "__main__":
    raise SystemExit(main(CASES))
