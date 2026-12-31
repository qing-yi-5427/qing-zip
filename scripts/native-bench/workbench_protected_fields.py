"""Check public UIA metadata for blank editors on private, isolated windows.

Generated ordinary fixtures only. Never request ValuePattern, enter a password,
open the vault, change a journal or start a batch job.
"""
from __future__ import annotations

import hashlib

from host import environment
from workbench import Access, cached_observation, launch, main, require
from workbench_batch import batch, generate, unchanged
from workbench_focus_windows import files, row

TEXT = 50020  # UIA_TextControlTypeId


@cached_observation
def metadata(w, label, role, *, protected=False, live=0):
    """Query exactly one named child, using the verified process and HWND."""
    w.wait_for(label, role)
    ax = w.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    query = ax.client.CreateCacheRequest()
    password = getattr(api, "UIA_IsPasswordPropertyId", 30019)
    setting = getattr(api, "UIA_LiveSettingPropertyId", 30135)
    for prop in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId,
                 api.UIA_ControlTypePropertyId, password, setting):
        query.AddProperty(prop)
    children = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    matches = []
    for index in range(children.Length):
        item = children.GetElement(index)
        if (item.CachedProcessId == ax.app.pid and item.CachedName == label
                and item.CachedControlType == role):
            matches.append(dict(label=label, role=role,
                                protected=item.GetCachedPropertyValue(password),
                                live=item.GetCachedPropertyValue(setting)))
    w.record.setdefault("metadata", []).extend(matches)
    expected = dict(label=label, role=role, protected=protected, live=live)
    require(matches == [expected], f"Expected {expected}, got {matches}")


def batch_fields(exe, root, out, result):
    originals = generate(root, 1)
    source = next(iter(originals))
    with launch(exe, [], root/"profile", out, result) as w, batch(w) as b:
        b.wait_for("输入路径  Ctrl+L")
        metadata(b, "批量处理    0 项", TEXT)
        b.button("输入路径  Ctrl+L")
        metadata(b, "输入压缩包的完整路径", Access.EDIT)
        b.button("添加", Access.BUTTON)
        metadata(b, "请先输入压缩包的完整路径。", Access.STATUS, live=1)
        b.shot("01-message")
        b.button("取消", Access.BUTTON)
        b.add(source)
        b.absent("请先输入压缩包的完整路径。")
        metadata(b, "批量处理    1 项", TEXT)
        b.button("设置本次密码", Access.BUTTON)
        metadata(b, "本次密码", Access.EDIT, protected=True)
        b.shot("02-empty")
        b.button("取消", Access.BUTTON)
        b.absent("本次密码")
        b.button("深度解压", Access.TAB)
        metadata(b, "保存到", Access.EDIT)
        b.button("解压选项", Access.BUTTON)
        metadata(b, "本批选中的原包密码", Access.EDIT, protected=True)
        metadata(b, "密码仅用于本批选中的原包。", TEXT)
        b.shot("03-options")
        b.button("完成", Access.BUTTON)
        b.absent("本批选中的原包密码")
        require(len(b.rows()) == 1, "Opening an editor changed the input list")
    unchanged(result, originals)


def files_fields(exe, root, out, result):
    with files(exe, root, out, result) as (w, _):
        w.button("左侧 密码与文件名编码", Access.BUTTON)
        metadata(w, "压缩包密码", Access.EDIT, protected=True)
        metadata(w, "文件名编码页", Access.EDIT)
        w.shot("01-empty")
        w.button("取消", Access.BUTTON)
        w.absent("压缩包密码")
        row(w, "左", "inside")


def damaged_notice(exe, root, out, result):
    profile = root/"profile"
    environment(profile.resolve(), False, {})
    path = profile/"local/qing-zip/BatchResume/pending.json"
    path.parent.mkdir(parents=True)
    broken = b'{"version":2,"revision":"fixture","plan":'
    with path.open("xb") as output:
        output.write(broken)
    with launch(exe, [], profile, out, result) as w:
        w.button("任务")
        with batch(w, "备份损坏的批次记录…") as b:
            b.wait_for("备份损坏记录", Access.BUTTON)
            metadata(b, "续跑记录不完整。请先备份记录，再开始新的解压批次。", TEXT, live=2)
            b.shot("01-alert")
    require(path.read_bytes() == broken, "Reading the notice changed the journal")
    result.update(journal_sha256=hashlib.sha256(broken).hexdigest())


if __name__ == "__main__":
    cases = (batch_fields, files_fields, damaged_notice)
    raise SystemExit(main({case.__name__: case for case in cases}))
