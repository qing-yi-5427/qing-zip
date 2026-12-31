"""Controlled external editor on disposable, private desktop fixtures only.

Create one local ZIP for each case. A protected case uses only its single
freshly generated, known input. No guessing, clipboard, installed editor,
shell, ambient profile, or launch from the contents of an archive.
"""
from __future__ import annotations

from contextlib import contextmanager
from pathlib import Path
import json
import secrets
import struct
import zipfile

import win32con as wc

from host import digest, environment, private_app, require
from workbench import Access, ROOT, TEXT, Window, archive, cached_observation, main, same_archive, until
from workbench_encrypted import form as encrypted_form
from workbench_protected_fields import metadata
from workbench_save_as import copy_review
from workbench_sessions import (context, edit, finish_helper, select_document,
                                sessions, setup_editor)
from workbench_vault import checked, launch, protected, type_known

DOC = "notes.txt"
SIDE = b"untouched sibling"
CHECK = "写回后结束本次编辑"
CHECKBOX = 50002
PROMPT = "压缩包密码"
ENDED = "本次编辑已结束。之后再编辑此副本不会写回原包。"
CONTINUE = "已写回，编辑会话仍然打开。后续更改需再次确认写回。"


def signature(path):
    stat = path.stat()
    return stat.st_ino, stat.st_size, stat.st_mtime_ns, digest(path)


def setup(root, out, result):
    base = (ROOT / "evidence").resolve(strict=True)
    require(root.resolve().is_relative_to(base) and out.resolve().is_relative_to(base)
            and root.name.startswith("qing-native-"), "Expected a disposable evidence directory")
    profile = root / "editor-profile"
    helper = setup_editor(profile, result)
    require(helper.resolve().parent == (profile / "temp").resolve(), "Helper outside profile")
    return profile, helper


@contextmanager
def private_editor(exe, sample, profile, helper, out, result):
    # Never use an automatic failure screenshot or control dump around secrets.
    env = environment(profile, False, {})
    require(env["QING_ZIP_ISOLATED"] == "1" and Path(env["LOCALAPPDATA"]) == profile / "local"
            and helper.parent == Path(env["TEMP"]), "Missing editor isolation")
    run = {}
    result.setdefault("runs", []).append(run)
    with private_app(exe, [sample], profile, run, extra_env={"QING_ZIP_TEST_EDITOR": str(helper)}) as app:
        w = Window(app, out, run)
        w.wait_for(DOC, Access.ENTRY)
        yield w


@cached_observation
def ending(w):
    ax = w.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    query = ax.client.CreateCacheRequest()
    state = getattr(api, "UIA_ToggleToggleStatePropertyId", 30086)
    for key in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId,
                api.UIA_ControlTypePropertyId, state):
        query.AddProperty(key)
    nodes = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    values = []
    for index in range(nodes.Length):
        node = nodes.GetElement(index)
        if (node.CachedProcessId == ax.app.pid and node.CachedName == CHECK
                and node.CachedControlType == CHECKBOX):
            values.append(node.GetCachedPropertyValue(state))
    require(values in ([0], [1]), "Missing or ambiguous end choice")
    return bool(values[0])


def review(w, *, finish):
    w.button("保存到外层", Access.BUTTON)
    w.wait_for("写回原包", Access.BUTTON)
    w.wait_for("文件  " + DOC)
    w.wait_for(CHECK, CHECKBOX)
    require(not ending(w), "A prior decision survived confirmation")
    if finish:
        w.button(CHECK, CHECKBOX)
        until(lambda: ending(w), "End choice did not apply")
    w.record.setdefault("finish_choices", []).append(ending(w))


def ended(w, document):
    w.wait_for(ENDED)
    w.wait_for("保留的副本  " + str(document))
    w.wait_for("查找已保留的编辑副本", Access.BUTTON)


def empty(w):
    w.wait_for(DOC, Access.ENTRY)
    sessions(w)
    w.wait_for("当前没有打开的工作副本。")
    w.absent("保存到外层")


def working_copy(w):
    area = w.app.profile / "local/qing-zip/EditedFiles"
    until(lambda: any(area.rglob(DOC + ".ready")), "Controlled editor not ready")
    markers = list(area.rglob(DOC + ".ready"))
    require(len(markers) == 1 and markers[0].resolve().is_relative_to(area.resolve()),
            "Unexpected or ambiguous document")
    marker = markers[0]
    pid = int(marker.read_text(encoding="ascii"))
    require(pid in w.app.pids() and pid != w.app.pid, "Helper outside job")
    doc = marker.with_suffix("")
    require(doc.read_bytes() == TEXT, "Decrypted working content differs")
    return doc, pid


def revise(w, document, pid, content):
    require(pid in w.app.pids() and pid != w.app.pid
            and document.resolve().is_relative_to(w.app.profile / "local/qing-zip/EditedFiles"),
            "Editor has left this trial")
    command = document.with_name(document.name + ".command")
    with command.open("x", encoding="utf8") as stream:
        stream.write("write:" + content)
    until(lambda: not command.exists() and document.read_bytes() == content.encode(),
          "The test editor did not save the current revision")


def direct(exe, root, out, result):
    profile, helper = setup(root, out, result)
    sample = root / "plain.zip"
    sample.write_bytes(archive({DOC: TEXT, "sibling.txt": SIDE}))
    before = signature(sample)
    first, second, later = "revision one", "revision two · 第二次", "detached revision"
    with private_editor(exe, sample, profile, helper, out, result) as w:
        doc, pid = edit(w, DOC, first)
        review(w, finish=True)
        w.shot("01-cancellable")
        w.key(wc.VK_ESCAPE)
        w.wait_for("检查更改")
        require(signature(sample) == before, "Cancellation changed the archive")
        review(w, finish=False)
        w.button("写回原包", Access.BUTTON)
        w.wait_for(CONTINUE, Access.STATUS)
        same_archive(sample, {DOC: first.encode(), "sibling.txt": SIDE})
        w.shot("02-continue")
        first_stamp = signature(sample)
        revise(w, doc, pid, second)
        sessions(w)
        w.wait_for("编辑器运行中   ·   " + DOC, Access.ENTRY)
        w.button("检查更改", Access.BUTTON)
        w.wait_for("待写回   ·   " + DOC)
        review(w, finish=True)
        require(signature(sample) == first_stamp, "Follow-up edit was committed automatically")
        w.button("写回原包", Access.BUTTON)
        ended(w, doc)
        same_archive(sample, {DOC: second.encode(), "sibling.txt": SIDE})
        final_stamp = signature(sample)
        w.shot("03-ended")
        revise(w, doc, pid, later)
        finish_helper(w, doc, pid)
        w.key(wc.VK_ESCAPE)
        empty(w)
        w.button("查找已保留的编辑副本", Access.BUTTON)
        w.wait_for("另存所选副本", Access.BUTTON)
        w.wait_for("打开所在位置", Access.BUTTON)
        until(lambda: any(i.name.endswith("plain.zip › " + DOC) for i in w.ax.snapshot()),
              "Retained entry omitted its origin")
        w.shot("04-retained")
        w.key(wc.VK_ESCAPE)
        w.key(wc.VK_ESCAPE)
    require(signature(sample) == final_stamp and doc.read_bytes() == later.encode(),
            "Detached change leaked into the archive or the copy was lost")
    result.update(cancel_preserved=True, explicit_continue=True, explicit_finish=True,
                  detached_revision_retained=True, archive_sha256=digest(sample))


def conflict(exe, root, out, result):
    profile, helper = setup(root, out, result)
    sample = root / "changed.zip"
    sample.write_bytes(archive({DOC: TEXT, "sibling.txt": SIDE}))
    recovered = root / "recovered"
    recovered.mkdir()
    edited = "keep this unsaved revision"
    replacement = {DOC: b"concurrent document", "other.txt": b"concurrent sibling"}
    with private_editor(exe, sample, profile, helper, out, result) as w:
        doc, pid = edit(w, DOC, edited)
        finish_helper(w, doc, pid)
        review(w, finish=True)
        sample.write_bytes(archive(replacement))
        changed = signature(sample)
        w.button("写回原包", Access.BUTTON)
        until(lambda: any(DOC in node.name and "父包或包内条目已变化" in node.name
                          for node in w.ax.snapshot()), "Missing parent conflict diagnostic")
        w.absent(ENDED)
        w.shot("01-conflict")
        w.key(wc.VK_ESCAPE)
        w.wait_for(DOC, Access.ENTRY)
        sessions(w)
        w.wait_for("父包已变化   ·   " + DOC, Access.ENTRY)
        w.shot("02-session-preserved")
        require(signature(sample) == changed and doc.read_bytes() == edited.encode(),
                "A conflict lost the copy or overwrote the current archive")
        copy_review(w, "另存副本", recovered)
        w.button("保存副本", Access.BUTTON)
        w.wait_for("已另存  " + str(recovered / DOC))
        w.shot("03-exported")
        w.button("结束且不写回…", Access.BUTTON)
        w.button("结束会话", Access.BUTTON)
        empty(w)
        w.key(wc.VK_ESCAPE)
    same_archive(sample, replacement)
    require(signature(sample) == changed and doc.read_bytes() == (recovered / DOC).read_bytes()
            == edited.encode(), "Conflict recovery changed the archive or the working bytes")
    result.update(newer_archive_preserved=True, editor_survived=True, save_as_verified=True,
                  archive_sha256=digest(sample), recovered_sha256=digest(recovered / DOC))


def verify_aes(path, size):
    with zipfile.ZipFile(path) as z:
        require(z.namelist() == [DOC], "Unexpected package members")
        item = z.getinfo(DOC)
        require(item.file_size == size and (item.flag_bits & 1) and item.compress_type == 99,
                "Changed ZIP entry is unprotected or has the wrong size")
        extra, fields = item.extra, []
        while extra:
            key, n = struct.unpack_from("<HH", extra)
            require(len(extra) >= 4 + n, "Truncated ZIP metadata")
            if key == 0x9901:
                fields.append(struct.unpack("<H2sBH", extra[4:4 + n]))
            extra = extra[4 + n:]
        require(len(fields) == 1 and fields[0][0] in (1, 2)
                and fields[0][1:3] == (b"AE", 3), "ZIP AES-256 was not retained")


def known(exe, root, out, result):
    profile, helper = setup(root, out, result)
    source = root / DOC
    source.write_bytes(TEXT)
    source_stamp = signature(source)
    sample = root / (DOC + ".zip")
    create_profile, read_profile = root / "create", root / "read"
    known_input = secrets.token_hex(14)
    payload = "protected revision · 已核对"
    # The password only enters masked fields. No captures of populated fields.
    with launch(exe, ["--compress-files", source], create_profile, out, result) as w:
        encrypted_form(w, "zip")
        for label in ("密码", "确认密码"):
            type_known(w, label, known_input)
        w.button("开始压缩", Access.BUTTON)
        w.wait_for("查看结果")
    verify_aes(sample, len(TEXT))
    before = signature(sample)
    with private_editor(exe, sample, profile, helper, out, result) as w:
        select_document(w, DOC)
        w.wait_for("选中项的更多操作", Access.BUTTON)
        context(w, DOC, Access.ENTRY)
        w.button("外部编辑…", Access.MENU)
        w.wait_for("打开工作副本", Access.BUTTON)
        metadata(w, PROMPT, Access.EDIT, protected=True)
        w.absent("显示密码")
        w.absent("成功解压后保存使用过的密码")
        w.button("打开工作副本", Access.BUTTON)
        w.wait_for("请输入压缩包密码。")
        require(not list(profile.rglob(DOC + ".ready")) and signature(sample) == before,
                "Empty review launched an editor or changed the package")
        w.shot("01-empty")
        type_known(w, PROMPT, known_input)
        w.button("打开工作副本", Access.BUTTON)
        w.wait_for("检查更改")
        w.absent(PROMPT)
        doc, pid = working_copy(w)
        revise(w, doc, pid, payload)
        finish_helper(w, doc, pid)
        review(w, finish=True)
        require(signature(sample) == before, "Archive changed before confirmation")
        w.shot("02-review")
        w.button("写回原包", Access.BUTTON)
        ended(w, doc)
        w.shot("03-complete")
        w.key(wc.VK_ESCAPE)
        empty(w)
        w.key(wc.VK_ESCAPE)
    verify_aes(sample, len(payload.encode()))
    saved = signature(sample)
    require(digest(sample) != before[-1], "No protected archive update")
    # Decode a copy through the ordinary extraction UI using the same known input.
    directory = root / "decoded"
    directory.mkdir()
    copy = directory / sample.name
    copy.write_bytes(sample.read_bytes())
    with launch(exe, ["--extract-here", copy], read_profile, out, result) as w:
        w.wait_for("需要密码")
        require(not (directory / DOC).exists(), "Data appeared before explicit input")
        type_known(w, "密码", known_input)
        w.button("继续", Access.BUTTON)
        w.wait_for("查看结果")
    require(signature(source) == source_stamp and signature(sample) == saved
            and digest(copy) == saved[-1], "Unexpected change outside the approved write")
    require({p.name for p in directory.iterdir()} == {DOC, copy.name}
            and (directory / DOC).read_bytes() == doc.read_bytes() == payload.encode(),
            "Decrypted revision differs from the controlled working copy")
    for private in (profile, create_profile, read_profile):
        checked(private, known_input, False)
    require(known_input not in json.dumps(result), "Sensitive data reached trial output")
    result.update(empty_rejected=True, protected_input=True, aes256_retained=True,
                  recovered_bytes=len(payload.encode()), vault_unchanged=True,
                  archive_sha256=digest(sample))


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: protected(case) for case in (direct, conflict, known)}))
