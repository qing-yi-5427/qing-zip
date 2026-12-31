"""Review sync deletions in a disposable private native workbench.

Only generated flat text files and an ordinary, unencrypted ZIP are involved.
No pre-existing targets, shell launch, clipboard, credentials or global input.
"""
from __future__ import annotations

from functools import partial
from io import BytesIO
import os
import zipfile

import win32con as wc

from browser import only
from creation_controls import seed
from host import digest
from workbench import Access, ROOT, cached_observation, hosted_scratch, launch, main, require, same_archive, until
from workbench_add import begin, source
from workbench_many_results import detail, put


ADD = "添加并替换同名文件"
SYNC = "同步所选范围"
FRESH = "仅更新已有文件"
CHECK = "核对同步清单"
REVIEW = "确认同步修改"
SUBMIT = "确认同步"
APPROVE = "已核对删除清单，按以上范围同步"
REQUIRED = "请先核对并确认删除清单。"
STALE_SOURCE = "来源或压缩包已变化，请刷新同步预览并重新确认。"
STALE_ARCHIVE = "压缩包已变化或无法确认版本。请刷新后重新选择。"
CHECKBOX = 50002
FOLDERS = ("docs", "notes")
NEWER = 1_736_899_200_000_000_000
LOCAL = b"local revision A"
REPLACEMENT = b"local revision B"


def removed(folder, generation):
    # Force the selected preview to expose both its leaf and full member
    # path. The other scope also contains a similarly named obsolete entry.
    return f"{folder}/remove-{folder}-{generation}-" + "old-" * 22 + "file.txt"


def inventory(generation):
    files = {"keep.txt": ("keep-" + generation).encode("ascii"),
             f"marker-{generation}.txt": b"visible generation",
             "docs-old/sibling.txt": b"sibling scope"}
    for folder in FOLDERS:
        files[f"{folder}/local.txt"] = b"outdated in archive"
        files[removed(folder, generation)] = b"only obsolete in its own folder"
    return files


def package(generation):
    data = BytesIO()
    with zipfile.ZipFile(data, "w", zipfile.ZIP_STORED) as z:
        for name, body in inventory(generation).items():
            z.writestr(zipfile.ZipInfo(name, (2022, 3, 8, 8, 30, 0)), body)
    return data.getvalue()


def identity(path):
    s = path.stat()
    require(s.st_ino != 0 and path.resolve(strict=True) == path, "Unexpected fixture identity")
    return dict(device=str(s.st_dev), file_id=str(s.st_ino), size=s.st_size,
                modified_ns=s.st_mtime_ns, sha256=digest(path))


def fixtures(root):
    require((hosted_scratch(root) or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve(strict=True) == root
            and root.is_relative_to((ROOT / "evidence").resolve(strict=True))
            and not any(root.iterdir()), "Use a new temporary G: worktree evidence directory")
    seed(root / "profile", reduceMotion=True, openAfter=False, closeAfter=False,
         addPreserve=False)
    put(root / "sync.zip", package("A"))
    same_archive(root / "sync.zip", inventory("A"))
    for folder in FOLDERS:
        base = root / folder
        base.mkdir()
        for name, data in (("local.txt", LOCAL), ("new.txt", ("new-" + folder).encode("ascii"))):
            put(base / name, data)
            os.utime(base / name, ns=(NEWER, NEWER))
    return {f"{folder}/{item}": identity(root / folder / item)
            for folder in FOLDERS for item in ("local.txt", "new.txt")}


def replace_owned(root, target, before, data):
    # Never use an application origin, display path or command-line path
    # as a replacement destination. Both operands are fresh test files.
    require(target in (root / "sync.zip", root / "docs" / "local.txt")
            and target.resolve(strict=True) == target and identity(target) == before,
            "Replacement target is not the fixture we just created")
    candidate = root / ("new-revision" + target.suffix)
    put(candidate, data)
    stamp = before["modified_ns"]
    os.utime(candidate, ns=(stamp, stamp))
    new = identity(candidate)
    require(new["file_id"] != before["file_id"] and new["sha256"] != before["sha256"]
            and new["modified_ns"] == stamp and new["size"] == before["size"],
            "Need different ordinary files with identical sizes and modification times")
    candidate.replace(target)
    require(identity(target) == new, "Unexpected replacement identity")
    return new


def intact(root, original, sources, generation):
    require(identity(root / "sync.zip") == original, "Stale approval changed the ZIP")
    same_archive(root / "sync.zip", inventory(generation))
    check_inputs(root, sources)


def check_inputs(root, sources):
    require({p.name for p in root.iterdir()} == {"sync.zip", "profile", *FOLDERS},
            "Unexpected output outside the reviewed ZIP")
    for folder in FOLDERS:
        require({p.name for p in (root / folder).iterdir()} == {"local.txt", "new.txt"},
                "Source inventory changed")
    require({key: identity(root / key) for key in sources} == sources,
            "Source contents, modification times or identities changed")


@cached_observation
def checked(w):
    ax = w.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    prop = getattr(api, "UIA_ToggleToggleStatePropertyId", 30086)
    query = ax.client.CreateCacheRequest()
    for key in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId,
                api.UIA_ControlTypePropertyId, prop):
        query.AddProperty(key)
    nodes = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    found = []
    for i in range(nodes.Length):
        node = nodes.GetElement(i)
        if (node.CachedProcessId == ax.app.pid and node.CachedName == APPROVE
                and node.CachedControlType == CHECKBOX):
            found.append(node.GetCachedPropertyValue(prop))
    require(found in ([0], [1]), "Missing or ambiguous deletion authorization")
    return int(found[0])


def mode(w, old, new):
    w.button("更新方式 " + old)
    w.button(new, Access.MENU)
    w.wait_for("更新方式 " + new)
    w.wait_for(CHECK if new == SYNC else "更新", Access.BUTTON)


def start(w, root):
    begin(w)
    w.wait_for("包内位置  根目录")
    source(w, root / "docs")
    mode(w, ADD, SYNC)


def review(w, result, folder, generation, *, guard=False):
    w.absent("正在核对同名项目…")
    w.button(CHECK, Access.BUTTON)
    w.wait_for(REVIEW)
    w.wait_for("将删除包内 1 项。提交时会再次核对来源与原包。")
    w.wait_for(APPROVE, CHECKBOX)
    path = removed(folder, generation)
    leaf = path.split("/")[-1]
    w.wait_for(leaf, Access.ENTRY)
    require([i.name for i in w.ax.snapshot() if i.role == Access.ENTRY] == [leaf],
            "Deletion preview includes an unrelated member")
    require(checked(w) == 0, "A prior review authorized the new deletion list")
    w.button(leaf, Access.ENTRY)
    require(detail(w, leaf, path) == leaf + "\n" + path, "Incorrect full deletion path")
    event = dict(member=path, initially_checked=False)
    result["reviews"].append(event)
    if guard:
        w.button(SUBMIT, Access.BUTTON)
        w.wait_for(REQUIRED)
        require(checked(w) == 0, "Submitting an unchecked review granted approval")
        event["unchecked_rejected"] = True
    w.button(APPROVE, CHECKBOX)
    until(lambda: checked(w) == 1, "Fresh deletion approval not reflected")
    event["approved"] = True
    w.shot(f"review-{len(result['reviews'])}")


def back(w):
    w.key(wc.VK_ESCAPE)
    w.wait_for(CHECK, Access.BUTTON)
    w.wait_for("更新方式 " + SYNC)
    w.absent(APPROVE)
    w.absent(SUBMIT)


def refusal(w, reason):
    w.button(SUBMIT, Access.BUTTON)
    w.wait_for(reason)
    w.wait_for(CHECK, Access.BUTTON)
    w.wait_for("更新方式 " + SYNC)
    w.absent("正在核对同名项目…")
    w.absent(APPROVE)
    w.absent(SUBMIT)
    w.shot("refused")


def stale_preview(w, result):
    # The old sheet still refers to A. A second review must fail before
    # presenting any deletion plan for B. Do not press the commit button.
    w.button(CHECK, Access.BUTTON)
    observed = {}

    def settled():
        names = [item.name for item in w.ax.snapshot()]
        hint = next((name for name in names if "压缩包" in name and
                     ("请刷新" in name or "请先刷新" in name or "请重新打开" in name)), "")
        plan = REVIEW in names or SUBMIT in names or APPROVE in names
        if not hint and not plan:
            return False
        observed.update(hint=hint, offered_plan=plan,
                        replacement_listed=removed("docs", "B").split("/")[-1] in names)
        return True

    until(settled, "Neither a stale-archive message nor a review appeared")
    result["stale_preview"] = observed
    w.shot("preview-after-replacement")
    require(observed["hint"] and not observed["offered_plan"] and not observed["replacement_listed"],
            "An out-of-date tab offered a deletion review for a different ZIP")
    w.absent(APPROVE)
    w.absent(SUBMIT)


def refresh(w):
    w.key(wc.VK_ESCAPE)
    w.wait_for("压缩包更多操作", Access.BUTTON)
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("刷新", Access.MENU)
    w.wait_for("marker-B.txt", Access.ENTRY)
    w.absent("marker-A.txt")


def commit(w, root, result, folder, generation, source_bytes, confirmed, after_selection):
    expected = inventory(generation)
    del expected[removed(folder, generation)]
    expected[f"{folder}/local.txt"] = source_bytes
    expected[f"{folder}/new.txt"] = ("new-" + folder).encode("ascii")
    w.button(SUBMIT, Access.BUTTON)
    path = root / "sync.zip"
    until(lambda: same_archive(path, expected), "Wrong members or content after sync", timeout=30)
    # Check and record the bytes before any list interaction. Even a later
    # navigation failure must not skip the post-shutdown archive check.
    confirmed.update(expected)
    result.update(published=identity(path), members=sorted(expected),
                  removed=removed(folder, generation), content_verified=True)
    # The old and new views share the marker and folder names. While the
    # refresh notice is present, their client coordinates differ by one row.
    w.absent("输入路径")
    early = w.ax.snapshot()
    result["while_publishing"] = {
        "refreshing": any(i.name == "正在刷新目录…" for i in early),
        "folder_rect": next((i.rect for i in early
                             if i.role == Access.ENTRY and i.name == folder + "/"), None),
    }
    w.wait_for("添加文件  ·  sync.zip  ·  已完成", Access.BUTTON)
    w.absent("正在刷新目录…")
    w.absent("归档已变更，刷新后再操作")
    w.wait_for("keep.txt", Access.ENTRY)
    w.wait_for("marker-" + generation + ".txt", Access.ENTRY)
    result["folder_rect"] = w.wait_for(folder + "/", Access.ENTRY).rect
    before = result["while_publishing"]
    if before["refreshing"] and before["folder_rect"]:
        require(before["folder_rect"] == result["folder_rect"],
                "Folder moved under the pointer when the refresh notice disappeared")
    w.button(folder + "/", Access.ENTRY)
    if after_selection:
        size = len(source_bytes) + len(expected[f"{folder}/new.txt"])
        state = f"已选 1 项，2 个文件  ·  {size} B"
        w.wait_for(state)
        require(not any(i.role == Access.MENU or i.name == "所选项目属性"
                        for i in w.ax.snapshot()), "Unexpected menu or properties before Enter")
        result["selected_after_sync"] = state
        w.shot("selected")
    w.key(wc.VK_RETURN)
    only(w, f"{folder}/local.txt", f"{folder}/new.txt")
    w.shot("result")
    result["navigated"] = True


def exercise(exe, root, out, result, *, case, after_selection=False):
    confirmed = {}
    inputs = fixtures(root)
    path = root / "sync.zip"
    profile = root / "profile"
    baseline = identity(path)
    generation, folder, source_bytes = "A", "docs", LOCAL
    result.update(original=baseline, inputs=inputs.copy(), reviews=[])
    verify_unchanged = True
    try:
        with launch(exe, [path], profile, out, result) as w:
            w.app.check(w.hwnd)
            require(w.app.exe == exe.resolve() and w.app.profile == profile.resolve()
                    and w.record["desktop"].startswith("QzBench")
                    and not w.record["webview_instrumented"]
                    and (profile / ".qing-bench").read_bytes() == b"isolated-v1",
                    "Private native workbench not confirmed")
            w.wait_for("marker-A.txt", Access.ENTRY)
            start(w, root)
            review(w, result, folder, generation)
            intact(root, baseline, inputs, generation)

            if case in ("change_sources", "change_mode", "stale_preview"):
                back(w)
                intact(root, baseline, inputs, generation)
                result["dismissed_without_change"] = True

            if case == "source_swap":
                inputs["docs/local.txt"] = replace_owned(
                    root, root / "docs" / "local.txt", inputs["docs/local.txt"], REPLACEMENT)
                source_bytes = REPLACEMENT
                result["replacement"] = inputs["docs/local.txt"]
                refusal(w, STALE_SOURCE)
                result["refusal"] = STALE_SOURCE
            elif case in ("archive_swap", "stale_preview"):
                baseline = replace_owned(root, path, baseline, package("B"))
                result["replacement"] = baseline
                generation = "B"
                if case == "stale_preview":
                    stale_preview(w, result)
                    # The stale source should also be recoverable via the normal
                    # close + refresh route. Inspect only; never submit here.
                    refresh(w)
                    intact(root, baseline, inputs, generation)
                    result["refresh_reached"] = True
                    w.shot("refreshed")
                    return
                refusal(w, STALE_ARCHIVE)
                result["refusal"] = STALE_ARCHIVE
                intact(root, baseline, inputs, generation)
                refresh(w)
                start(w, root)
            elif case == "change_sources":
                folder = "notes"
                w.button("清空", Access.BUTTON)
                w.absent("清空")
                source(w, root / folder)
                w.wait_for("更新方式 " + SYNC)
            elif case == "change_mode":
                mode(w, SYNC, FRESH)
                w.absent(CHECK)
                w.absent(APPROVE)
                w.shot("different-mode")
                mode(w, FRESH, SYNC)
            else:
                raise AssertionError("Unexpected review scenario")

            intact(root, baseline, inputs, generation)
            review(w, result, folder, generation, guard=True)
            intact(root, baseline, inputs, generation)
            result["unchanged_before_fresh_commit"] = True
            verify_unchanged = False
            commit(w, root, result, folder, generation, source_bytes, confirmed, after_selection)
    finally:
        check_inputs(root, inputs)
        result.update(inputs_verified=True, final_archive=identity(path))
        if confirmed:
            same_archive(path, confirmed)
            require(identity(path) == result["published"], "Closing the workbench changed the ZIP")
            result["content_verified_after_exit"] = True
        if verify_unchanged:
            intact(root, baseline, inputs, generation)
            result["target_protected"] = True


CASES = {name: partial(exercise, case=name) for name in (
    "source_swap", "archive_swap", "change_sources", "change_mode", "stale_preview",
)}

CASES["change_mode_settled"] = partial(exercise, case="change_mode", after_selection=True)


if __name__ == "__main__":
    raise SystemExit(main(CASES))
