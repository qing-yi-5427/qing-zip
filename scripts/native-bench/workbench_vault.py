"""Known credential round-trips via user controls in disposable desktop profiles.

One ephemeral known password per fixture. Never print field values, capture
populated fields, put credentials in arguments or use a global clipboard.
"""
from contextlib import contextmanager
import json
from pathlib import Path
import secrets
import time
import zipfile

import win32con as wc

from host import environment, private_app, require
from workbench import Access, TEXT, Window, main, until

NOTE = "Project note"
EMPTY = "还没有保存密码。"
SAVE = "成功解压后保存使用过的密码"


@contextmanager
def launch(exe, args, profile, out, record):
    # Deliberately avoid workbench.launch's automatic failure screenshot.
    run = {}
    record.setdefault("runs", []).append(run)
    env = environment(profile.resolve(), False, {})
    require(env["QING_ZIP_ISOLATED"] == "1" and Path(env["LOCALAPPDATA"]) == profile/"local",
            "Missing profile isolation")
    with private_app(exe, args, profile, run) as app:
        yield Window(app, out, run)


def database(profile):
    return profile/"local"/"OpenBandiZip"/"passwords.dpapi"


def checked(profile, known, expected):
    db = database(profile)
    if expected:
        require(db.read_bytes().startswith(b"OBZV1\0"), "Vault is not in the expected DPAPI envelope")
    else:
        require(not db.exists(), "Unexpected persistence before user confirmation")
    for file in profile.rglob("*"):
        if file.is_file():
            data = file.read_bytes()
            for encoding in ("utf8", "utf-16le"):
                require(known.encode(encoding) not in data, "Unexpected clear text in test profile")


def type_known(w, field, known):
    w.button(field, Access.EDIT)
    # A posted click can return before the next UIA frame. Do not type
    # until the *only* focused control is the requested input.
    def ready():
        current = [(node.name, node.role) for node in w.ax.snapshot() if node.focus]
        return current == [(field, Access.EDIT)]

    until(ready, "Requested password field did not acquire exclusive focus", 2)
    require(w.wait_for(field, Access.EDIT).focus, "Secret field is not focused")
    w.input.text(known)
    require(all(known not in node.name for node in w.ax.snapshot()), "Secret in UIA label")


def book(w):
    w.button("密码本", Access.BUTTON)
    w.wait_for("添加", Access.BUTTON)


def add(w, known, label=NOTE):
    w.button("添加", Access.BUTTON)
    type_known(w, "密码", known)
    w.button("添加备注")
    w.button("备注", Access.EDIT)
    require(w.wait_for("备注", Access.EDIT).focus, "Missing note focus")
    w.input.text(label)
    w.button("保存", Access.BUTTON)
    w.wait_for(label, Access.ENTRY)


def selection_actions(w, *, enabled, picker=True):
    """Verify the in-process window exposes the same disablement to UIA."""
    w.ax.request_enablement()
    labels = {"删除", "查看"}
    if picker:
        labels.add("使用所选密码")

    states = {}

    def read():
        items = [item for item in w.ax.snapshot() if item.role == Access.BUTTON
                 and item.name in labels]
        states.clear()
        states.update((item.name, item.enabled) for item in items)
        return len(items) == len(labels) and states == {name: enabled for name in labels}

    until(read, "Unexpected vault action availability", timeout=3)
    w.record["actions"].append(["enabled", states])


def manage(exe, root, out, result):
    known = secrets.token_hex(14)
    profile = root/"profile"
    with launch(exe, [], profile, out, result) as w:
        book(w)
        w.wait_for(EMPTY)
        w.shot("01-empty")
        add(w, known)
        w.shot("02-saved")
    checked(profile, known, True)
    with launch(exe, [], root/"other", out, result) as w:
        book(w)
        w.wait_for(EMPTY)
        w.absent(NOTE)
    checked(root/"other", known, False)
    with launch(exe, [], profile, out, result) as w:
        book(w)
        w.wait_for(NOTE, Access.ENTRY)
        selection_actions(w, enabled=False, picker=False)
        w.button(NOTE, Access.ENTRY)
        selection_actions(w, enabled=True, picker=False)
        w.button("查看")
        # Even the visually revealed editor must stay protected in UIA.
        # Never request its value or capture the window during this step.
        from workbench_protected_fields import metadata
        metadata(w, "已保存密码", Access.EDIT, protected=True)
        for _ in range(2):
            w.button("显示密码")
            metadata(w, "已保存密码", Access.EDIT, protected=True)
            require(all(known not in i.name for i in w.ax.snapshot()), "Secret in UIA")
        w.key(wc.VK_ESCAPE)
        w.wait_for(NOTE, Access.ENTRY)
        w.button("查看")
        metadata(w, "已保存密码", Access.EDIT, protected=True)
        w.key(wc.VK_ESCAPE)
        result["protected_on_toggle_and_reopen"] = True
        w.button("删除", Access.BUTTON)
        w.wait_for("删除保存的密码")
        w.shot("03-confirm")
        w.key(wc.VK_ESCAPE)
        w.wait_for(NOTE, Access.ENTRY)
        w.button("删除", Access.BUTTON)
        w.wait_for("删除保存的密码")
        w.button("删除", Access.BUTTON)
        w.wait_for(EMPTY)
        w.shot("04-deleted")
    checked(profile, known, True)
    result.update(second_profile_empty=True, cancel_delete_kept_entry=True, delete_confirmed=True)


def pick(w):
    w.button("从密码本选择")
    w.button(NOTE, Access.ENTRY)
    w.button("使用所选密码")
    w.absent("使用所选密码")


def create(exe, root, out, result, known, use_book):
    profile = root/"profile"
    folder = root/"project"
    folder.mkdir()
    (folder/"file.txt").write_bytes(TEXT)
    with launch(exe, ["--compress-folder", folder], profile, out, result) as w:
        w.button("设置密码")
        if use_book:
            pick(w)
        else:
            type_known(w, "密码", known)
            type_known(w, "确认密码", known)
        w.button("开始压缩")
        w.wait_for("查看结果")
    path = root/"project.zip"
    with zipfile.ZipFile(path) as z:
        require(z.getinfo("project/file.txt").flag_bits & 1, "Fixture entry is not encrypted")
    require((folder/"file.txt").read_bytes() == TEXT, "Creation changed the input")
    target = root/"result"
    target.mkdir()
    copy = target/path.name
    copy.write_bytes(path.read_bytes())
    return copy, target/"project"/"file.txt"


def unlabelled(exe, root, out, result):
    known = secrets.token_hex(14)
    profile = root/"profile"
    with launch(exe, [], profile, out, result) as w:
        book(w)
        w.button("添加", Access.BUTTON)
        require(w.wait_for("密码", Access.EDIT).focus, "No initial password focus")
        w.absent("备注")
        w.shot("01-empty")
        type_known(w, "密码", known)
        w.button("保存", Access.BUTTON)
        w.wait_for("未命名密码", Access.ENTRY)
        w.shot("02-added")
    checked(profile, known, True)
    result.update(optional_note=True, input_focused=True)


def choose(exe, root, out, result):
    known = secrets.token_hex(14)
    profile = root/"profile"
    with launch(exe, [], profile, out, result) as w:
        book(w)
        add(w, known)
    checked(profile, known, True)
    stored = database(profile).read_bytes()
    path, output = create(exe, root, out, result, known, True)
    original = path.read_bytes()
    with launch(exe, ["--extract-here", path], profile, out, result) as w:
        w.wait_for("需要密码")
        require(not output.exists(), "Unexpected output before manual selection")
        w.shot("01-prompt")
        w.button("从密码本选择")
        w.wait_for("使用所选密码")
        selection_actions(w, enabled=False)
        w.shot("02-choose")
        w.button("使用所选密码")
        w.key(wc.VK_RETURN)
        w.absent("请先选择一项。")
        w.wait_for("使用所选密码")
        selection_actions(w, enabled=False)
        require(not w.wait_for(NOTE, Access.ENTRY).focus, "Implicit credential selection")
        w.key(wc.VK_DOWN)
        require(w.wait_for(NOTE, Access.ENTRY).focus, "Down did not focus the only record")
        selection_actions(w, enabled=True)
        w.shot("02-selected")
        w.key(wc.VK_ESCAPE)
        w.wait_for("需要密码")
        require(not output.exists(), "Unexpected output following cancellation")
        pick(w)
        require(not output.exists(), "Selection should not start the job")
        w.button("继续", Access.BUTTON)
        until(lambda: output.read_bytes() == TEXT, "Manual selection did not restore source bytes")
        w.wait_for("查看结果")
        w.shot("03-complete")
    checked(profile, known, True)
    require(stored == database(profile).read_bytes(), "Selection changed the password book")
    require(path.read_bytes() == original, "Extraction changed the original")
    result.update(explicit_choice=True, cancelled_choice_did_not_extract=True, bytes_verified=True)


def remember(exe, root, out, result):
    known = secrets.token_hex(14)
    profile = root/"profile"
    path, output = create(exe, root, out, result, known, False)
    original = path.read_bytes()
    checked(profile, known, False)
    with launch(exe, ["--extract-here", path], profile, out, result) as w:
        w.wait_for("需要密码")
        type_known(w, "密码", known)
        w.button(SAVE)
        w.key(wc.VK_ESCAPE)
        w.absent("需要密码")
        require(not output.exists(), "Cancellation unexpectedly extracted the file")
    checked(profile, known, False)
    with launch(exe, ["--extract-here", path], profile, out, result) as w:
        w.wait_for("需要密码")
        w.button(SAVE)
        w.shot("01-consent")
        w.button("继续", Access.BUTTON)
        w.wait_for("请输入密码。")
        type_known(w, "密码", known)
        w.button("继续", Access.BUTTON)
        until(lambda: output.read_bytes() == TEXT, "Manual input did not restore source bytes")
        w.wait_for("查看结果")
        w.shot("02-complete")
    checked(profile, known, True)
    require(path.read_bytes() == original, "Extraction changed the original")
    result.update(cancelled_input_not_saved=True, success_saved=True, bytes_verified=True)


def preference(exe, root, out, result):
    """An individual extraction can opt out without changing a saved preference."""
    known = secrets.token_hex(14)
    profile = root/"profile"
    settings = profile/"local"/"qing-zip"/"native"/"settings-v1.json"
    label = "解压成功后保存用过的密码"

    def toggle(enabled):
        with launch(exe, [], profile, out, result) as w:
            scale = w.input.scale
            w.input.resize(round(scale*1060), round(scale*1180))
            time.sleep(.2)
            w.button("设置", Access.BUTTON)
            w.button(label)
            until(lambda: json.loads(settings.read_bytes())["preferences"]["remember"] is enabled,
                  "Preference did not reach disposable settings")
            w.shot("01-enabled" if enabled else "03-disabled")

    toggle(True)
    path, output = create(exe, root, out, result, known, False)
    before = path.read_bytes()
    checked(profile, known, False)
    with launch(exe, ["--extract-here", path], profile, out, result) as w:
        w.wait_for("需要密码")
        w.button(SAVE)
        w.shot("02-opt-out")
        type_known(w, "密码", known)
        w.button("继续", Access.BUTTON)
        until(lambda: output.read_bytes() == TEXT, "Opted-out extraction failed")
        w.wait_for("查看结果")
    checked(profile, known, False)
    require(json.loads(settings.read_bytes())["preferences"]["remember"] is True,
            "Per-job override changed the preference")
    destination = root/"another"
    destination.mkdir()
    copy = destination/path.name
    copy.write_bytes(before)
    with launch(exe, ["--extract-here", copy], profile, out, result) as w:
        w.wait_for("需要密码")
        type_known(w, "密码", known)
        w.button("继续", Access.BUTTON)
        until(lambda: (destination/"project"/"file.txt").read_bytes() == TEXT,
              "Extraction using the saved preference failed")
        w.wait_for("查看结果")
    checked(profile, known, True)
    existing = database(profile).read_bytes()
    toggle(False)
    checked(profile, known, True)
    require(database(profile).read_bytes() == existing, "Preference change modified the book")
    require(copy.read_bytes() == path.read_bytes() == before, "Extraction modified the source")
    result.update(persisted=True, opted_out_once=True, save_disabled_without_deleting=True)


def layout(exe, root, out, result):
    """Single-row sheets share the prompt bounds; user-resized windows stay put."""
    known = secrets.token_hex(14)
    profile = root/"profile"
    path, output = create(exe, root, out, result, known, False)
    checked(profile, known, False)
    before = path.read_bytes()
    with launch(exe, ["--extract-here", path], profile, out, result) as w:
        w.wait_for("需要密码")
        time.sleep(.14)
        prompt = w.app.info(w.hwnd)["rect"]
        w.button("从密码本选择")
        w.wait_for(EMPTY)
        w.shot("01-empty")
        require(w.app.info(w.hwnd)["rect"] == prompt, "Opening an empty picker moved the prompt")
        w.button("添加", Access.BUTTON)
        w.button("添加备注")
        w.wait_for("备注", Access.EDIT)
        w.shot("02-note")
        require(w.app.info(w.hwnd)["rect"] == prompt, "Optional note moved the window")
        w.key(wc.VK_ESCAPE)
        w.wait_for(EMPTY)
        add(w, known)
        require(w.app.info(w.hwnd)["rect"] == prompt, "First row moved the window")
        w.key(wc.VK_ESCAPE)
        w.wait_for("需要密码")
        scale = w.input.scale
        w.input.resize(round(scale*600), round(scale*418))
        time.sleep(.2)
        manual = w.app.info(w.hwnd)["rect"]
        require(manual != prompt, "Fixture did not resize the prompt")
        w.button("从密码本选择")
        w.wait_for("使用所选密码")
        for i in range(1, 6):
            # Same single synthetic input throughout. Only the public notes differ.
            if w.wait_for("添加", Access.BUTTON).rect[3] > w.wait_for("使用所选密码").rect[1] - 16*scale:
                w.wheel(2, x=14, y=260)
            add(w, known, f"Project {i}")
            require(w.app.info(w.hwnd)["rect"] == manual, "Picker reset a manual size")
        w.shot("03-manual")
        w.key(wc.VK_ESCAPE)
        w.wait_for("需要密码")
        require(w.app.info(w.hwnd)["rect"] == manual, "Returning reset a manual size")
        w.key(wc.VK_ESCAPE)
        require(not output.exists(), "Editing the book started extraction")
    checked(profile, known, True)
    with launch(exe, ["--extract-here", path], profile, out, result) as w:
        w.wait_for("需要密码")
        w.button("从密码本选择")
        w.wait_for("Project 5", Access.ENTRY)
        w.shot("04-six")
        expanded = w.app.info(w.hwnd)["rect"]
        require(expanded[3]-expanded[1] > prompt[3]-prompt[1], "Six rows did not expand the sheet")
        w.ax.point(NOTE, Access.ENTRY)
        entries = sorted((i for i in w.ax.snapshot() if i.role == Access.ENTRY),
                         key=lambda entry: entry.rect[1])
        require(len(entries) == 6, "Missing visible records in the expanded chooser")
        selection_actions(w, enabled=False)
        for key, index in ((wc.VK_END, -1), (wc.VK_HOME, 0), (wc.VK_DOWN, 1), (wc.VK_UP, 0)):
            w.key(key)
            require(w.wait_for(entries[index].name, Access.ENTRY).focus, "Lost row focus")
        selection_actions(w, enabled=True)
        w.shot("05-first")
        w.button("Project 5", Access.ENTRY)
        w.button("使用所选密码", Access.BUTTON)
        w.wait_for("需要密码")
        w.button("继续", Access.BUTTON)
        until(lambda: output.read_bytes() == TEXT, "Selected record did not restore the input")
        w.wait_for("查看结果")
    checked(profile, known, True)
    require(path.read_bytes() == before, "Source changed")
    result.update(prompt=prompt, manual=manual, expanded=expanded, rows=6, user_size_respected=True)


def protected(fn):
    def run(exe, root, out, result):
        require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "An isolated native build is required")
        try:
            fn(exe, root, out, result)
        except Exception as exc:
            # Avoid dumping control lists or traced field input to logs.
            lines, tb = [], exc.__traceback__
            while tb:
                lines.append((tb.tb_frame.f_code.co_name, tb.tb_lineno))
                tb = tb.tb_next
            raise RuntimeError(f"{type(exc).__name__} at {lines}") from None
        require("passwords.dpapi" not in json.dumps(result), "Unexpected profile data in report")
    return run


if __name__ == "__main__":
    raise SystemExit(main({fn.__name__: protected(fn) for fn in (manage, choose, remember, unlabelled, preference, layout)}))
