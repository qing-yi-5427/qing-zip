"""Exercise real nested tabs, explicit save decisions and controlled editor copies.

The input/profile tree belongs to one trial. The only editor is built locally
from the inert test helper, and its document must be inside that trial's
EditedFiles directory. No installed editor, associations or global input.
"""
from __future__ import annotations

from contextlib import contextmanager
import hashlib
from io import BytesIO
import json
from pathlib import Path
import subprocess
import time
import zipfile

import win32api
import win32con as wc
import win32gui

from browser import click_key
from host import environment, private_app, require
from workbench_windows import close, forward
from native_images import release_cli
from workbench import Access, KEY, ROOT, TEXT, Window, archive, launch, main, same_archive, until


def context(w, name, role):
    x, y = w.ax.point(name, role)
    w.app.check(w.hwnd)
    scale = w.input.scale
    point = win32api.MAKELONG(round(x*scale), round(y*scale))
    for message, state in [(wc.WM_MOUSEMOVE, 0), (wc.WM_RBUTTONDOWN, wc.MK_RBUTTON),
                           (wc.WM_RBUTTONUP, 0)]:
        w.app.check(w.hwnd)
        win32gui.PostMessage(w.hwnd, message, state, point)
    w.record["actions"].append(["context", name, x, y])
    time.sleep(.09)


def close_window(w):
    w.app.check(w.hwnd)
    win32gui.PostMessage(w.hwnd, wc.WM_CLOSE, 0, 0)
    w.record["actions"].append(["close"])


def tabs(w, names):
    def current():
        found = [i.name for i in w.ax.snapshot() if i.role == Access.TAB]
        return len(found) == len(names) and sorted(found) == sorted(names)
    until(current, f"Expected only these tabs: {names}")
    w.record["actions"].append(["tabs", *names])


def inside(w, member, expected):
    w.button(member, Access.ENTRY)
    w.submit()
    w.wait_for(expected, Access.ENTRY)


def select_document(w, member):
    # Pick the document at a different point than its ancestor ZIP. This
    # fixture tests the rename/edit states independently of double-click timing.
    x, y = w.ax.point(member, Access.ENTRY)
    x -= 22
    w.input.click(x, y)
    w.record["actions"].append(["document", member, x, y])
    time.sleep(.1)


def rename(w, member, target):
    select_document(w, member)
    w.key(wc.VK_F2)
    require(w.wait_for("包内完整名称", Access.EDIT).focus, "Rename input lacks focus")
    w.input.text(target)
    w.button("保存名称")
    w.wait_for(target, Access.ENTRY)
    w.wait_for("inner.zip 有尚未写回的修改")


def layers(root):
    file = root/"outer.zip"
    inner = archive({"old.txt": TEXT, "sibling.bin": b"unchanged"})
    middle = archive({"inner.zip": inner, "second.txt": b"keep"})
    original = archive({"middle.zip": middle, "first.txt": b"outer"})
    file.write_bytes(original)
    return file, original


def saved_layers(file):
    with zipfile.ZipFile(file) as z:
        middle = z.read("middle.zip")
    same_archive(file, {"middle.zip": middle, "first.txt": b"outer"})
    with zipfile.ZipFile(BytesIO(middle)) as z:
        inner = z.read("inner.zip")
    same_archive(BytesIO(middle), {"inner.zip": inner, "second.txt": b"keep"})
    return same_archive(BytesIO(inner), {"new.txt": TEXT, "sibling.bin": b"unchanged"})


def assert_recent(profile, expected):
    settings = profile/"local/qing-zip/native/settings-v1.json"
    prefs = json.loads(settings.read_text(encoding="utf8"))["preferences"]
    require(not set(prefs["recent"]).difference(map(str, expected)), "Private copy in recent files")


def open_layers(w):
    inside(w, "middle.zip", "second.txt")
    inside(w, "inner.zip", "old.txt")
    tabs(w, ["outer.zip", "middle.zip", "inner.zip"])


def close_all(exe, root, out, result):
    sample, original = layers(root)
    profile = root/"profile"
    with launch(exe, [sample], profile, out, result) as w:
        open_layers(w)
        rename(w, "old.txt", "new.txt")
        w.button("middle.zip", Access.TAB)
        inside(w, "inner.zip", "new.txt")
        tabs(w, ["outer.zip", "middle.zip", "inner.zip"])
        require(sample.read_bytes() == original, "Nested change escaped before save")
        w.shot("01-reused")
        context(w, "inner.zip", Access.TAB)
        w.button("关闭全部标签", Access.MENU)
        w.wait_for("保存并继续")
        w.shot("02-close-review")
        w.button("放弃更改…")
        w.wait_for("放弃更改并关闭")
        click_key(w, wc.VK_RETURN, held=True)
        w.wait_for("放弃更改并关闭")
        w.shot("03-discard-review")
        w.key(wc.VK_ESCAPE)
        w.wait_for("new.txt", Access.ENTRY)
        tabs(w, ["outer.zip", "middle.zip", "inner.zip"])
        require(sample.read_bytes() == original, "Cancelled discard changed outer file")
        until(lambda: w.wait_for("inner.zip", Access.TAB).focus, "Cancelled close lost tab focus")
        w.key(wc.VK_LEFT)
        w.wait_for("second.txt", Access.ENTRY)
        w.key(wc.VK_RIGHT)
        w.wait_for("new.txt", Access.ENTRY)
        context(w, "inner.zip", Access.TAB)
        w.button("关闭全部标签", Access.MENU)
        w.button("保存并继续")
        until(lambda: saved_layers(sample), "Two-layer writeback")
        tabs(w, [])
        w.shot("04-after")
    assert_recent(profile, [sample])
    result.update(reused_dirty_tab=True, cancelled_discard=True, zipped_levels_verified=3,
                  closed_all=True, private_paths_not_recent=True)


def close_others(exe, root, out, result):
    sample, original = layers(root)
    other = root/"other.zip"
    other.write_bytes(archive({"other.txt": b"unrelated"}))
    extra = other.read_bytes()
    with launch(exe, [other, sample], root/"profile", out, result) as w:
        w.wait_for("middle.zip", Access.ENTRY)
        inside(w, "middle.zip", "second.txt")
        inside(w, "inner.zip", "old.txt")
        rename(w, "old.txt", "new.txt")
        tabs(w, ["other.zip", "outer.zip", "middle.zip", "inner.zip"])
        context(w, "inner.zip", Access.TAB)
        w.button("关闭其他标签", Access.MENU)
        tabs(w, ["outer.zip", "middle.zip", "inner.zip"])
        w.shot("01-keep-family")
        w.button("outer.zip", Access.TAB)
        w.wait_for("first.txt", Access.ENTRY)
        context(w, "outer.zip", Access.TAB)
        w.button("关闭其他标签", Access.MENU)
        w.button("放弃更改…")
        w.button("放弃更改并关闭")
        tabs(w, ["outer.zip"])
        w.shot("02-only-outer")
    require(sample.read_bytes() == original and other.read_bytes() == extra,
            "Discard changed the original or unrelated file")
    result.update(ancestors_preserved=True, descendants_discarded=True, originals_preserved=True)


def save_exit(exe, root, out, result):
    sample, original = layers(root)
    with launch(exe, [sample], root/"profile", out, result, accept_exit=True) as w:
        open_layers(w)
        rename(w, "old.txt", "new.txt")
        close_window(w)
        w.wait_for("保存并继续")
        w.key(wc.VK_ESCAPE)
        w.wait_for("new.txt", Access.ENTRY)
        require(sample.read_bytes() == original, "Cancelling exit wrote the original")
        close_window(w)
        w.shot("01-exit")
        w.button("保存并继续")
        until(lambda: not w.app.alive(), "Confirmed exit should close normally")
    saved_layers(sample)
    result.update(cancelled_exit=True, save_and_exit=True, zipped_levels_verified=3)


def conflict(exe, root, out, result):
    sample, original = layers(root)
    replacement = archive({"concurrent.txt": b"must survive"})
    with launch(exe, [sample], root/"profile", out, result, accept_exit=True) as w:
        open_layers(w)
        rename(w, "old.txt", "new.txt")
        require(sample.read_bytes() == original, "Changed outer file too early")
        sample.write_bytes(replacement)
        close_window(w)
        w.button("保存并继续")
        w.wait_for("写回进度  已写回 1 层")
        until(lambda: any("middle.zip" in i.name and "父包或包内条目已变化" in i.name
                          for i in w.ax.snapshot()), "No readable conflict and affected file")
        w.shot("01-conflict")
        w.key(wc.VK_ESCAPE)
        w.wait_for("new.txt", Access.ENTRY)
        tabs(w, ["outer.zip", "middle.zip", "inner.zip"])
        w.wait_for("middle.zip 有尚未写回的修改")
        w.absent("inner.zip 有尚未写回的修改")
        require(sample.read_bytes() == replacement, "Attempted save replaced newer file")
        close_window(w)
        w.wait_for("保存并继续")
        w.shot("02-unresolved-middle")
        w.button("放弃更改…")
        w.button("放弃更改并关闭")
        until(lambda: not w.app.alive(), "Explicit discard should finish exit")
    require(sample.read_bytes() == replacement, "Exit changed replacement")
    result.update(external_change_preserved=True, pending_work_survived=True)


def password_cancel(exe, root, out, result):
    source = root/"known.txt"
    source.write_bytes(TEXT)
    vault = root/"locked.7z"
    env = environment(root/"fixture", False, None)
    cli = release_cli(exe)
    creation = subprocess.run([cli, "create", vault, source, "--format", "7z",
                               "--header-encryption", "--password-stdin"],
                              input=(KEY+"\n").encode(), cwd=root, env=env, timeout=35,
                              capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW)
    require(creation.returncode == 0 and vault.is_file(), "Known-password fixture failed")
    original = archive({vault.name: vault.read_bytes(), "unrelated.txt": b"keep"})
    sample = root/"outer.zip"
    sample.write_bytes(original)
    profile = root/"profile"
    with launch(exe, [sample], profile, out, result) as w:
        w.button(vault.name, Access.ENTRY)
        w.submit()
        w.wait_for("密码", Access.EDIT)
        w.shot("01-prompt")
        existed = bool(list(profile.rglob("locked.7z")))
        w.key(wc.VK_ESCAPE)
        w.wait_for("unrelated.txt", Access.ENTRY)
        if existed:
            until(lambda: not list(profile.rglob("locked.7z")), "Cancelled workspace remained")
        sessions(w)
        w.wait_for("当前没有打开的工作副本。")
        w.key(wc.VK_ESCAPE)
        w.wait_for("unrelated.txt", Access.ENTRY)
        w.button(vault.name, Access.ENTRY)
        w.submit()
        require(w.wait_for("密码", Access.EDIT).focus, "Known-password field not focused")
        w.input.text(KEY)
        w.button("继续")
        w.wait_for(source.name, Access.ENTRY)
        w.button(sample.name, Access.TAB)
        inside(w, vault.name, source.name)
        tabs(w, [sample.name, vault.name])
        w.shot("02-reused")
    assert_recent(profile, [sample])
    require(sample.read_bytes() == original, "Read-only visit changed original")
    for path in profile.rglob("settings-v1.json"):
        require(KEY.encode() not in path.read_bytes(), "Known credential in preferences")
    result.update(cancelled_before_read=True, reused_unlocked_tab=True, original_retained=True)


def bad_inner(exe, root, out, result):
    sample = root/"outer.zip"
    original = archive({"broken.zip": b"invalid nested payload", "keep.txt": TEXT})
    sample.write_bytes(original)
    profile = root/"profile"
    with launch(exe, [sample], profile, out, result) as w:
        w.button("broken.zip", Access.ENTRY)
        w.submit()
        w.wait_for("关闭对话框", Access.BUTTON)
        w.shot("01-open-failed")
        w.key(wc.VK_ESCAPE)
        w.wait_for("keep.txt", Access.ENTRY)
        until(lambda: not list(profile.rglob("broken.zip")), "Provisional file was retained")
        sessions(w)
        w.wait_for("当前没有打开的工作副本。")
        w.absent("保存到外层")
        w.shot("02-no-session")
        w.key(wc.VK_ESCAPE)
        tabs(w, [sample.name])
    require(sample.read_bytes() == original, "Invalid inner harmed outer")
    result.update(no_orphan=True, original_retained=True)


def sessions(w):
    w.key(wc.VK_F10)
    w.button("编辑中的文件", Access.MENU)
    w.wait_for("查找已保留的编辑副本")


@contextmanager
def editor_launch(exe, sample, profile, helper, out, result):
    """Only the test binary built into the new temporary directory may launch."""
    run = {}
    result.setdefault("runs", []).append(run)
    with private_app(exe, [sample], profile, run, extra_env={"QING_ZIP_TEST_EDITOR": str(helper)},
                     accept_exit=True) as app:
        w = Window(app, out, run)
        try:
            yield w
        except Exception:
            if app.alive() and win32gui.IsWindow(w.hwnd):
                try:
                    w.shot("failure")
                    run["last_controls"] = [i.name for i in w.ax.snapshot()][:60]
                except Exception:
                    pass
            raise


def setup_editor(profile, result):
    env = environment(profile, False, None)
    helper = Path(env["TEMP"])/"Controlled Editor.exe"
    require(helper.resolve().is_relative_to(profile) and not helper.exists(),
            "Editor destination outside private profile or already present")
    source = ROOT/"qzip-gui/tests/fixtures/editor.rs"
    subprocess.run(["rustc", "--edition=2021", source, "-o", helper], check=True,
                   cwd=profile, env=env, timeout=50, capture_output=True,
                   creationflags=subprocess.CREATE_NO_WINDOW)
    result["fixture_source_sha256"] = hashlib.sha256(source.read_bytes()).hexdigest()
    prefs = profile/"local/qing-zip/native/settings-v1.json"
    prefs.parent.mkdir(parents=True, exist_ok=True)
    with prefs.open("x", encoding="utf8") as handle:
        json.dump(dict(schema=1, preferences={"editor": str(helper)}), handle)
    return helper


def edit(w, member, payload):
    select_document(w, member)
    w.wait_for("选中项的更多操作", Access.BUTTON)
    context(w, member, Access.ENTRY)
    w.button("外部编辑…", Access.MENU)
    w.button("打开工作副本")
    w.wait_for("检查更改")
    area = w.app.profile/"local/qing-zip/EditedFiles"
    until(lambda: any(area.rglob(member + ".ready")), "Controlled editor not running")
    markers = list(area.rglob(member+".ready"))
    require(len(markers) == 1, "Ambiguous editor instance")
    marker = markers[0]
    require(marker.resolve().is_relative_to(area), "Unexpected marker")
    pid = int(marker.read_text(encoding="ascii"))
    require(pid in w.app.pids() and pid != w.app.pid, "Unexpected editor process")
    document = marker.with_suffix("")
    require(document.read_bytes() == TEXT, "Unexpected initial working content")
    with document.with_name(document.name + ".command").open("x", encoding="utf8") as handle:
        handle.write("write:"+payload)
    until(lambda: document.with_name(document.name + ".saved").is_file() and
          document.read_bytes() == payload.encode(), "Edited bytes not saved")
    return document, pid


def finish_helper(w, path, pid):
    require(pid in w.app.pids() and path.resolve().is_relative_to(w.app.profile),
            "Control path outside the trial")
    with path.with_name(path.name + ".command").open("x", encoding="ascii") as handle:
        handle.write("exit")
    until(lambda: pid not in w.app.pids(), "Controlled process still active")


def external(exe, root, out, result):
    member = "edit.txt"
    payload = "revision two · 只在确认后写回"
    sample = root/"outside.zip"
    profile = root/"profile"
    helper = setup_editor(profile, result)
    original = archive({"inner.zip": archive({member: TEXT, "unchanged": b"same"}),
                        "outer.txt": b"never changed"})
    sample.write_bytes(original)
    with editor_launch(exe, sample, profile, helper, out, result) as w:
        inside(w, "inner.zip", member)
        path, pid = edit(w, member, payload)
        require(w.wait_for("编辑器运行中   ·   " + member).focus, "New editor not selected")
        w.shot("01-working")
        finish_helper(w, path, pid)
        w.key(wc.VK_ESCAPE)
        sessions(w)
        status = "启动进程已退出，可能仍在编辑   ·   " + member
        w.button(status)
        w.button("检查更改")
        w.wait_for("待写回   ·   " + member)
        w.shot("02-changed")
        w.button("保存到外层")
        w.wait_for("写回原包")
        w.shot("03-save-review")
        w.key(wc.VK_ESCAPE)
        w.wait_for("检查更改")
        require(sample.read_bytes() == original, "Cancelling save modified outside archive")
        w.key(wc.VK_ESCAPE)
        close_window(w)
        w.wait_for("写回并继续")
        w.shot("04-exit-review")
        w.button("写回并继续")
        until(lambda: not w.app.alive(), "Save-and-close did not exit")
    with zipfile.ZipFile(sample) as z:
        inner = z.read("inner.zip")
    same_archive(sample, {"inner.zip": inner, "outer.txt": b"never changed"})
    same_archive(BytesIO(inner), {member: payload.encode(), "unchanged": b"same"})
    require(path.read_bytes() == payload.encode(), "Edited copy deleted after normal exit")
    updated = sample.read_bytes()
    path.write_bytes(b"retained revision after close")
    with editor_launch(exe, sample, profile, helper, out, result) as w:
        w.wait_for("inner.zip", Access.ENTRY)
        sessions(w)
        w.button("查找已保留的编辑副本")
        w.wait_for("另存所选副本")
        until(lambda: any(i.name.endswith("outside.zip › inner.zip › edit.txt")
                          for i in w.ax.snapshot()), "Missing archive origin in retained row")
        w.shot("05-after-restart")
        w.key(wc.VK_ESCAPE)
        w.key(wc.VK_ESCAPE)
    require(sample.read_bytes() == updated, "Later copy changes updated outside archive")
    result.update(cancel_save=True, confirmed_nested_write=True, retained=True,
                  found_by_origin_after_restart=True, later_edit_not_written=True)


def two_editors(exe, root, out, result):
    first, second = "a.txt", "handoff-b.txt"
    sample = root/"separate.zip"
    profile = root/"profile"
    helper = setup_editor(profile, result)
    original = archive({first: TEXT, second: TEXT, "third.bin": b"same"})
    sample.write_bytes(original)
    with editor_launch(exe, sample, profile, helper, out, result) as w:
        a, first_pid = edit(w, first, "save only this")
        w.key(wc.VK_ESCAPE)
        b, second_pid = edit(w, second, "keep as copy only")
        w.key(wc.VK_ESCAPE)
        sessions(w)
        w.wait_for("编辑器运行中   ·   " + first)
        w.wait_for("已转交子进程   ·   " + second)
        w.absent("切换到内层")
        w.shot("01-separate")
        finish_helper(w, a, first_pid)
        finish_helper(w, b, second_pid)
        w.key(wc.VK_ESCAPE)
        close_window(w)
        w.wait_for("写回并继续")
        w.button("结束且不写回…")
        w.wait_for("结束编辑")
        w.wait_for(second)
        w.shot("02-discard-b-only")
        w.button("结束编辑")
        w.wait_for("写回并继续")
        require(sample.read_bytes() == original, "First decision changed the original")
        w.shot("03-save-a-only")
        w.button("写回并继续")
        until(lambda: not w.app.alive(), "Second editor prevented exit")
    same_archive(sample, {first: b"save only this", second: TEXT, "third.bin": b"same"})
    require(a.read_bytes() == b"save only this" and b.read_bytes() == b"keep as copy only",
            "External copies were changed or removed")
    result.update(tracked_child=True, independent_decisions=True, both_copies_retained=True)


def forward_during_exit(exe, root, out, result):
    sample, original = layers(root)
    incoming = root/"forwarded.zip"
    extra = archive({"from-elsewhere.txt": b"separate"})
    incoming.write_bytes(extra)
    with launch(exe, [sample], root/"profile", out, result) as w:
        open_layers(w)
        rename(w, "old.txt", "new.txt")
        close_window(w)
        w.wait_for("保存并继续")
        forward(w, root, [incoming.name])
        w.wait_for("保存并继续")
        require(sample.read_bytes() == original, "Second instance accepted write for us")
        w.shot("01-still-reviewing")
        w.button("保存并继续")
        w.wait_for("from-elsewhere.txt", Access.ENTRY)
        tabs(w, [incoming.name])
        w.shot("02-late-request")
    saved_layers(sample)
    require(incoming.read_bytes() == extra, "Late request was changed or lost")
    result.update(late_handoff=True, reviewed_tabs_only=True, newer_request_preserved=True)


def files_hold(exe, root, out, result):
    sample, original = layers(root)
    with launch(exe, [sample], root/"profile", out, result) as w:
        open_layers(w)
        w.key(wc.VK_F6)
        other = w.app.hwnd(predicate=lambda h: h != w.hwnd)
        pane = Access(w.app, other)
        until(lambda: any("old.txt" in i.name for i in pane.snapshot()), "F6 did not load inner")
        w.key(wc.VK_F4)
        w.wait_for("文件管理窗口仍在使用内层压缩包。请先关闭相关窗口。")
        w.shot("01-in-use")
        w.key(wc.VK_ESCAPE)
        tabs(w, ["outer.zip", "middle.zip", "inner.zip"])
        w.wait_for("old.txt", Access.ENTRY)
        require(any("old.txt" in i.name for i in pane.snapshot()), "Leased pane lost archive")
        close(w.app, other)
        until(lambda: w.app.windows() == [w.hwnd], "F6 still running")
        w.key(wc.VK_F4)
        w.wait_for("second.txt", Access.ENTRY)
        tabs(w, ["outer.zip", "middle.zip"])
        w.shot("02-released")
    require(sample.read_bytes() == original, "Read-only pane changed the input")
    result.update(explicit_hold=True, released_on_window_close=True, original_retained=True)


def rejected_edit(exe, root, out, result):
    sample, original = layers(root)
    with launch(exe, [sample], root/"profile", out, result) as w:
        open_layers(w)
        select_document(w, "old.txt")
        w.key(wc.VK_F2)
        require(w.wait_for("包内完整名称", Access.EDIT).focus, "Rename input not focused")
        w.input.text("sibling.bin")
        w.button("保存名称")
        w.wait_for("关闭对话框", Access.BUTTON)
        w.shot("01-collision")
        w.key(wc.VK_ESCAPE)
        w.wait_for("old.txt", Access.ENTRY)
        w.wait_for("sibling.bin", Access.ENTRY)
        w.absent("inner.zip 有尚未写回的修改")
        w.key(wc.VK_F4)
        w.wait_for("second.txt", Access.ENTRY)
        inside(w, "inner.zip", "old.txt")
        w.wait_for("sibling.bin", Access.ENTRY)
        w.shot("02-reopened")
    require(sample.read_bytes() == original, "Rejected edit affected outer archive")
    result.update(rename_collision=True, reopened_clean=True, original_retained=True)


def cross_tab(exe, root, out, result):
    """Two single clicks at identical client coordinates belong to different tabs."""
    sample, original = layers(root)
    with launch(exe, [sample], root/"profile", out, result) as w:
        inside(w, "middle.zip", "second.txt")
        x, y = w.ax.point("inner.zip", Access.ENTRY)
        start = w.input.click(x, y)
        w.key(wc.VK_RETURN)
        tx, ty = w.ax.point("old.txt", Access.ENTRY)
        require((x, y) == (tx, ty), "Fixture does not exercise same-pixel selection")
        second = w.input.click(tx, ty)
        result.update(same_coordinate=[x, y], interval_ms=(second-start)*1000)
        require(0 < second-start < .5, "Inter-click gap too long to prove this regression")
        w.wait_for("重命名", Access.BUTTON)
        w.wait_for("old.txt", Access.ENTRY)
        w.absent("解压此项")
        w.shot("01-other-tab")
        w.key(wc.VK_F2)
        w.wait_for("包内完整名称", Access.EDIT)
        w.key(wc.VK_ESCAPE)
        w.wait_for("old.txt", Access.ENTRY)
        # Reset the native click sequence at a different point before a
        # genuine same-item double click on the active tab.
        w.input.click(tx - 24, ty)
        time.sleep(.095)
        w.input.click(tx - 24, ty)
        w.wait_for("解压此项")
        w.shot("02-double-click")
        w.key(wc.VK_ESCAPE)
        w.wait_for("old.txt", Access.ENTRY)
    require(sample.read_bytes() == original, "A click modified the archive")
    result.update(document_selected=True, accidental_preview=False, explicit_preview=True)


CASES = {fn.__name__: fn for fn in (close_all, close_others, save_exit, conflict,
                                    password_cancel, bad_inner, external, two_editors,
                                    forward_during_exit, files_hold, rejected_edit, cross_tab)}

if __name__ == "__main__":
    raise SystemExit(main(CASES))
