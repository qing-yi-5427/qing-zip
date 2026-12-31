"""Check compression presets across separate app launches in one disposable profile."""
from __future__ import annotations

from functools import partial
import json

import win32con as wc

from creation_controls import begin, choose, click, complete, current, read_prefs, seed, settings
from creation_reader import contents, exact_output, seven_metadata
from workbench import Access, KEY, TEXT, launch, require, until


PARAMETERS = {
    "method", "qa-volume", "qa-threads", "oa-dictionary", "oa-solid", "oa-solid-block",
    "oa-word-size", "oa-test-after", "oa-store-mtime", "oa-store-ctime", "oa-store-atime",
    "oa-archive-time", "oa-preserve-atime",
}


def save(w, *, replacement=False, cancel=False):
    click(w, "保存为预设…", Access.BUTTON)
    require(w.wait_for("预设名称", Access.EDIT).focus, "Preset name field not focused")
    w.input.text("daily")
    w.button("保存", Access.BUTTON)
    if replacement:
        w.wait_for("已存在同名预设，再次确认后会替换它。")
        if cancel:
            w.shot("02-review")
            w.button("取消", Access.BUTTON)
        else:
            w.button("确认替换", Access.BUTTON)
    w.wait_for("开始压缩", Access.BUTTON)


def check(profile, source, method):
    prefs = read_prefs(profile)
    records = prefs.get("profiles", [])
    require(len(records) == 1, "Expected one saved preset")
    header = records[0]
    require(set(header) == {"name", "format", "level", "levelVersion", "parameters"},
            "Unexpected preset properties")
    require((header["name"], header["format"], header["levelVersion"]) == ("daily", "7z", 2),
            "Unexpected preset name, format or schema")
    params = header["parameters"]
    require(set(params) == PARAMETERS, "Missing or unexpected advanced options")
    require(params["method"] == method and header["level"] == (0 if method == "Copy" else 5),
            "Wrong preset parameters")
    encoded = json.dumps(records, ensure_ascii=False)
    require(KEY.encode() not in settings(profile).read_bytes() and source.name not in encoded
            and str(source.parent).replace("\\", "\\\\") not in encoded,
            "Sensitive or source data in preset")
    return header


def preset(exe, root, out, result, *, shell=False):
    """Saving an in-memory choice must not be confused with durable storage."""
    profile = root / "profile"
    source = root / "preset-example.txt"
    source.write_bytes(TEXT)
    args = ["--compress-files", source] if shell else []
    with launch(exe, args, profile, out, result, accept_exit=shell) as w:
        begin(w, None if shell else source, shell=shell)
        choose(w, "格式", "7Z")
        choose(w, "方法", "LZMA2")
        click(w, "设置密码")
        for field in ("密码", "确认密码"):
            click(w, field, Access.EDIT)
            w.input.text(KEY)
        save(w)
        w.wait_for("应用当前预设", Access.BUTTON)
        w.shot("01-first-save")
        result["saved_in_window"] = True
        if not shell:
            until(lambda: check(profile, source, "LZMA2"), "Initial preset was not persisted")
        before = read_prefs(profile).get("profiles", [])
        choose(w, "方法", "Copy")
        save(w, replacement=True, cancel=True)
        require(read_prefs(profile).get("profiles", []) == before, "Cancelled change mutated preset")
        save(w, replacement=True)
        w.shot("03-replaced")
        w.button("取消", Access.BUTTON)
    require(source.read_bytes() == TEXT and not list(root.glob("*.7z")), "Unexpected output while saving")
    result.update(persisted_count=len(read_prefs(profile).get("profiles", [])),
                  settings_file=settings(profile).is_file())
    # Check the real restarted sheet even if no JSON appeared, so a lost
    # shell preset has visual evidence as well as a missing file.
    with launch(exe, [], profile, out, result) as w:
        begin(w, source)
        choices = [i for i in w.ax.snapshot() if i.name.startswith("套用预设 ")]
        result["preset_on_restart"] = len(choices) == 1
        w.shot("04-restart")
        require(result["preset_on_restart"], "Saved preset absent after restart")
        check(profile, source, "Copy")
        choose(w, "套用预设", "daily")
        click(w, "应用当前预设", Access.BUTTON)
        w.wait_for("套用压缩预设")
        w.shot("05-format-confirm")
        w.button("取消", Access.BUTTON)
        require(current(w, "格式") == "ZIP", "Cancelled preset application changed the format")
        click(w, "应用当前预设", Access.BUTTON)
        w.button("应用", Access.BUTTON)
        require((current(w, "格式"), current(w, "方法"), current(w, "压缩级别")) == ("7Z", "Copy", "0"),
                "Applying preset lost stored method")
        w.shot("06-applied")
        complete(w)
        w.shot("07-created")
    output = exact_output(root, ".7z")
    _, entries = seven_metadata(exe, root, output)
    require(len(entries) == 1 and entries[0]["Path"] == source.name
            and entries[0]["Method"] == "Copy", "Actual output does not match applied preset")
    require(contents(exe, root, output) == TEXT == source.read_bytes(), "Preset changed bytes")
    with launch(exe, [], profile, out, result) as w:
        w.button("设置", Access.BUTTON)
        for _ in range(12):
            item = w.wait_for("压缩预设", Access.BUTTON)
            if item.rect[3] <= w.app.info(w.hwnd)["client"][3] - 10*w.input.scale:
                break
            w.wheel(2)
        w.button("压缩预设", Access.BUTTON)
        w.wait_for("删除所选预设")
        w.shot("08-delete")
        w.button("删除所选预设", Access.BUTTON)
        until(lambda: read_prefs(profile).get("profiles") == [], "Preset deletion not saved")
        w.button("压缩预设", Access.BUTTON)
        w.wait_for("暂无预设。在新建压缩包的高级选项中可以保存常用设置。")
        w.shot("09-empty")
        w.key(wc.VK_ESCAPE)
    require(read_prefs(profile).get("profiles") == [], "Preset survived deletion")
    result.update(method="Copy", bytes_verified=True, no_secret_or_path=True, deleted=True)


def old_levels(exe, root, out, result):
    """Old level 9 means maximum. New level 9 is an exact value."""
    profile = root / "profile"
    common = dict(format="brotli", level="9", parameters={})
    seed(profile, profiles=[dict(common, name="old"), dict(common, name="current", levelVersion=2)])
    with launch(exe, [], profile, out, result) as w:
        begin(w)
        for preset_name, expected in (("old", "11"), ("current", "9")):
            choose(w, "套用预设", preset_name)
            click(w, "应用当前预设", Access.BUTTON)
            w.button("应用", Access.BUTTON)
            require((current(w, "格式"), current(w, "压缩级别")) == ("BROTLI", expected),
                    "Incorrect historical preset level conversion")
            w.shot("01-" + preset_name)
        w.key(wc.VK_ESCAPE)
    result.update(legacy_level=11, current_level=9)


CASES = {"preset": preset, "shell_preset": partial(preset, shell=True), "old_levels": old_levels}
